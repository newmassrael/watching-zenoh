// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `oracle-provenance-gate`: every foreign-oracle root the test harness resolves is judged by
//! a provenance mechanism, and every route to a stamped one reaches that judgement.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! oracle_provenance_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every foreign oracle root this tree resolves is judged by a provenance mechanism, and every
//! route to one reaches that judgement. Provisioner coverage: each resolved `target/<root>` is
//! covered by the zenohd oracle pin gate, asked for the roots it covers rather than copied; by a
//! stamp the owning script writes, found by resolving the root literal to the shell variable it is
//! assigned to and requiring a `vendored_oracle_stamp_root` call on it under
//! `$WZ_ARTIFACTS/target/<root>`; or by a test fixture of the store keyed by its inputs
//! (`scripts/lib/fixtures.toml`), whose product is the root: a pin that moves is a new key, so the
//! store never answers it with what another pin made. Consumer coverage: every
//! `artifact("target/<root>...")` site of the resolver crate reaches what judges its root, the
//! provenance assertion of a stamped one, directly or through a resolver that does, and for a
//! fixture's the door that makes it present at the key the tree asks for; a root of wz's own products
//! or state under the same `target` is no oracle and is named in `OWN_ROOTS` with what it holds, a
//! row no route resolves, or one a mechanism judges, being a failure; and a site that joins
//! the checkout's `target` itself is counted and refused, since it reads a directory no provisioner
//! writes once an artifact root is set. Lane-scoped roots and the routes not required because of them are printed. It judges
//! routes and records, never freshness, which is the runtime's to answer.
//!
//! # Differences from the script
//! 1. The roots `oracle_pin_gate.py` judges are read in process, from the same derivation
//!    `--roots` prints (`super::oracle_pin_gate::population` over `scripts/build-zenohd.sh`),
//!    where the script runs that gate. The script refuses when the pin gate's file is missing or
//!    the run fails; the port refuses on the same file's absence and on the build script's, which
//!    is the one way `--roots` fails. The selftest's pin gate that judges nothing is a reader
//!    that answers no root.
//! 2. Every file is the corpus's (tracked, and untracked but not ignored), where the script reads
//!    the disk; the selftest's fixtures are corpora in memory, where the script writes them to a
//!    temporary directory.
//! 3. A resolver library that is missing while a test still resolves a root is refused with a
//!    message, where the script stops on a `FileNotFoundError`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use super::oracle_pin_gate::population;
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const RESOLVER_LIB: &str = "crates/wz-integration-tests/src/lib.rs";
const RESOLVER_TESTS: &str = "crates/wz-integration-tests/tests";
// The pico oracles' resolvers live in the build-helper crate, because the pico ABI crate's own
// tests read them too and cannot share a build graph with the harness; the ABI crate's tests are
// read for the same reason the harness's are.
const SHARED_RESOLVERS: &str = "crates/wz-codegen-build/src/pico_oracle.rs";
const PICO_ABI_TESTS: &str = "crates/wz-capi-pico/tests";
const PIN_GATE: &str = "scripts/lib/oracle_pin_gate.py";
const PIN_GATE_NAME: &str = "oracle_pin_gate.py";
const STAMP_LIB: &str = "scripts/lib/vendored-oracle.sh";
const BUILD_SCRIPT: &str = "scripts/build-zenohd.sh";
const FIXTURES: &str = "scripts/lib/fixtures.toml";
/// The fixture store whose key is its inputs; the others keep what a recipe made under its own rule.
const KEYED_STORE: &str = "fixtures";

/// The roots under `target` that hold nothing of another implementation, and what each holds: the
/// harness resolves them as it resolves an oracle, and no pin says what they should be.
const OWN_ROOTS: [(&str, &str); 4] = [
    (
        ".wz-port-reservation.lock",
        "the lock the test processes of one tree reserve their ports under",
    ),
    (
        "debug",
        "cargo's own dev profile: the wz programs the lane built before its tests",
    ),
    (
        "pico-forms",
        "wz's pico library in its two forms, linked again by its fixture on each run",
    ),
    (
        "release",
        "cargo's own release profile: the wz programs the lane built before its tests",
    ),
];

static RESOLVED_ROOT_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"(?:\bartifact|(?P<checkout>project_root\(\)\s*\.\s*join))\(\s*"target/(?P<root>[A-Za-z0-9._-]+)"#,
        pyre::NONE,
    )
});
static SHELL_ASSIGN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*([A-Za-z_][A-Za-z0-9_]*)="(?:\$\{[A-Za-z_][A-Za-z0-9_]*:-)?\$(?:WZ_ARTIFACTS|\{WZ_ARTIFACTS\})/target/([A-Za-z0-9._-]+)\}?""#,
        pyre::M,
    )
});
static STAMP_CALL_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"vendored_oracle_stamp_root\s+"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?""#,
        pyre::NONE,
    )
});
const ASSERT_FNS: [&str; 2] = ["assert_oracle_provenance", "assert_zenoh_pico_oracle_fresh"];
const ENSURE_FNS: [&str; 2] = ["ensure_fixture", "ensure_fixture_with"];
static FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*[(<]",
        pyre::NONE,
    )
});

/// How a file of the tree is named in a message: under the corpus's root when it has one.
fn shown(corpus: &Corpus, rel: &str) -> String {
    match corpus.root() {
        Some(root) => root.join(rel).display().to_string(),
        None => rel.to_string(),
    }
}

/// Which `target/…` roots `oracle_pin_gate.py` judges, as its `--roots` answers.
fn pin_gate_roots(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    if corpus.file(PIN_GATE).is_none() {
        return Err(format!(
            "oracle-provenance-gate: FAIL -- {PIN_GATE} is missing"
        ));
    }
    let refused = |why: String| {
        format!(
            "oracle-provenance-gate: FAIL -- `{PIN_GATE} --roots` exited \
             1; it is this gate's only reading of which roots that \
             mechanism covers.\n{why}"
        )
    };
    let text = match corpus.text(BUILD_SCRIPT) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(refused(format!(
                "oracle-pin-gate: FAIL -- {} is missing",
                shown(corpus, BUILD_SCRIPT)
            )))
        }
        Err(e) => return Err(refused(e.to_string())),
    };
    Ok(population(text)
        .into_iter()
        .filter_map(|line| line.strip_prefix("target/").map(str::to_string))
        .collect())
}

/// Roots whose owning script stamps them, mapped to that script's path.
fn stamped_roots(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for script in corpus.glob("scripts/*.sh")? {
        let Some(text) = corpus.text(&script).map_err(|e| e.to_string())? else {
            continue;
        };
        let stamped_vars: BTreeSet<&str> = STAMP_CALL_RE
            .finditer(text)
            .iter()
            .map(|m| m.g(1))
            .collect();
        if stamped_vars.is_empty() {
            continue;
        }
        for m in SHELL_ASSIGN_RE.finditer(text) {
            if stamped_vars.contains(m.g(1)) {
                found
                    .entry(m.g(2).to_string())
                    .or_insert_with(|| script.clone());
            }
        }
    }
    Ok(found)
}

/// Roots a fixture of the keyed store makes, mapped to that fixture's name.
fn fixture_roots(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    let Some(text) = corpus.text(FIXTURES).map_err(|e| e.to_string())? else {
        return Ok(BTreeMap::new());
    };
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("oracle-provenance-gate: FAIL -- {FIXTURES}: {e}"))?;
    let mut found = BTreeMap::new();
    let fixtures = table.get("fixture").and_then(toml::Value::as_array);
    for fixture in fixtures.into_iter().flatten() {
        let word = |key: &str| fixture.get(key).and_then(toml::Value::as_str);
        if word("store").is_some_and(|store| store != KEYED_STORE) {
            continue;
        }
        let products = fixture.get("products").and_then(toml::Value::as_array);
        for product in products.into_iter().flatten() {
            let root = product
                .as_str()
                .and_then(|path| path.strip_prefix("target/"));
            if let (Some(name), Some(root)) = (word("name"), root) {
                let root = root.split('/').next().unwrap_or(root);
                found
                    .entry(root.to_string())
                    .or_insert_with(|| name.to_string());
            }
        }
    }
    Ok(found)
}

/// The `fn` a line sits inside, searching upward: its name and its line.
fn enclosing_fn<'t>(lines: &[&'t str], index: usize) -> Option<(&'t str, usize)> {
    (0..=index)
        .rev()
        .find_map(|i| FN_RE.match_(lines[i]).map(|m| (m.g(1), i)))
}

/// The source of the function opening at `start`, by brace balance over whole lines.
fn fn_body(lines: &[&str], start: usize) -> String {
    let mut depth: i64 = 0;
    let mut out: Vec<&str> = Vec::new();
    let mut opened = false;
    for line in &lines[start..] {
        out.push(line);
        depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
        opened |= line.contains('{');
        if depth <= 0 && opened {
            break;
        }
    }
    out.join("\n")
}

fn calls_one_of(body: &str, names: &[&str]) -> bool {
    names.iter().any(|f| body.contains(&format!("{f}(")))
}

fn reaches_assertion(body: &str) -> bool {
    calls_one_of(body, &ASSERT_FNS)
}

/// A resolver-layer site that names a `target/<root>` oracle path.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Route {
    file: String,
    line: usize,
    root: String,
    holder: String,
    reaches: bool,
    /// Its function makes a fixture present.
    ensures: bool,
    /// Spelled through `project_root()`: the checkout, where no product is once a root is set.
    checkout: bool,
}

/// Every resolver-layer site that names a `target/<root>` oracle path.
fn resolved_routes(corpus: &Corpus) -> Result<Vec<Route>, String> {
    let mut sources = vec![RESOLVER_LIB.to_string(), SHARED_RESOLVERS.to_string()];
    sources.extend(test_sources::files(corpus, RESOLVER_TESTS));
    sources.extend(test_sources::files(corpus, PICO_ABI_TESTS));
    let mut routes = Vec::new();
    for path in sources {
        let Some(text) = corpus.text(&path).map_err(|e| e.to_string())? else {
            continue;
        };
        let lines = py::splitlines(text);
        for (index, line) in lines.iter().enumerate() {
            for m in RESOLVED_ROOT_RE.finditer(line) {
                let (holder, body) = match enclosing_fn(&lines, index) {
                    None => ("<module scope>", String::new()),
                    Some((holder, fn_start)) => (holder, fn_body(&lines, fn_start)),
                };
                routes.push(Route {
                    file: path.clone(),
                    line: index + 1,
                    root: m.g(2).to_string(),
                    holder: holder.to_string(),
                    reaches: reaches_assertion(&body),
                    ensures: calls_one_of(&body, &ENSURE_FNS),
                    checkout: m.get(1).is_some(),
                });
            }
        }
    }
    Ok(routes)
}

/// Resolver functions that reach the assertion, so a caller of one is covered; one hop.
fn delegating_resolvers(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let text = match corpus.text(RESOLVER_LIB) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(format!(
                "oracle-provenance-gate: FAIL -- {RESOLVER_LIB} is missing"
            ))
        }
        Err(e) => {
            return Err(format!(
                "oracle-provenance-gate: FAIL -- {RESOLVER_LIB}: {e}"
            ))
        }
    };
    let lines = py::splitlines(text);
    let mut reached = BTreeSet::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some(m) = FN_RE.match_(line) {
            if reaches_assertion(&fn_body(&lines, index)) {
                reached.insert(m.g(1).to_string());
            }
        }
    }
    Ok(reached)
}

/// Which roots the pin gate judges.
type PinnedReader = dyn Fn(&Corpus) -> Result<BTreeSet<String>, String>;

/// The run over `corpus`: its report, or the script's `SystemExit` message.
fn run(
    corpus: &Corpus,
    pinned_reader: &PinnedReader,
    own_roots: &[(&str, &str)],
) -> Result<Report, String> {
    let mut fail: Vec<String> = Vec::new();
    if corpus.file(STAMP_LIB).is_none() {
        return Err(format!(
            "oracle-provenance-gate: FAIL -- {STAMP_LIB} is missing; it is what every \
             provisioner stamps through, so its absence means no root can be covered."
        ));
    }
    let routes = resolved_routes(corpus)?;
    if routes.is_empty() {
        return Err(format!(
            "oracle-provenance-gate: FAIL -- derived ZERO resolved oracle roots from \
             {RESOLVER_LIB} and {RESOLVER_TESTS}. A gate that found no subjects must not \
             report a pass; the reader has lost its population (a renamed resolver crate, \
             or a resolver that builds its path some other way)."
        ));
    }
    let pinned = pinned_reader(corpus)?;
    let stamped = stamped_roots(corpus)?;
    let fixtures = fixture_roots(corpus)?;
    if pinned.is_empty() && stamped.is_empty() && fixtures.is_empty() {
        return Err(
            "oracle-provenance-gate: FAIL -- derived ZERO provenance mechanisms. Every \
             oracle root would be uncovered by construction, which is a broken reader \
             rather than a finding."
                .to_string(),
        );
    }
    let delegates = delegating_resolvers(corpus)?;
    let mut report = Report::default();

    let roots: BTreeSet<&str> = routes.iter().map(|r| r.root.as_str()).collect();
    for name in &roots {
        if pinned.contains(*name) {
            report.out(format!(
                "  oracle-provenance-gate: PIN-GATE   target/{name} -- {PIN_GATE_NAME}"
            ));
        } else if let Some(script) = stamped.get(*name) {
            report.out(format!(
                "  oracle-provenance-gate: STAMPED    target/{name} -- {script}"
            ));
        } else if let Some(fixture) = fixtures.get(*name) {
            report.out(format!(
                "  oracle-provenance-gate: FIXTURE    target/{name} -- {fixture} of {FIXTURES}"
            ));
        } else if let Some((_, what)) = own_roots.iter().find(|(own, _)| own == name) {
            report.out(format!(
                "  oracle-provenance-gate: OWN        target/{name} -- {what}"
            ));
        } else {
            fail.push(format!(
                "  oracle-provenance-gate: UNJUDGED   target/{name} -- resolved by the \
                 test harness and covered by NO provenance mechanism.\n    \
                 A foreign oracle that nothing grades survives a pin bump, a branch \
                 switch and a rebase unchanged, and a stale one does not look stale: it \
                 renders a confident verdict against an implementation this tree no \
                 longer carries (R2240 measured that on the SHM zenohd oracle).\n    \
                 Fix: have the script that assigns this root call \
                 `vendored_oracle_stamp_root \"$VAR\" \"$token\"` on the SAME variable, \
                 after the build succeeds, or make the root the product of a fixture \
                 of {FIXTURES}."
            ));
        }
    }

    for (own, _) in own_roots {
        let judge = if pinned.contains(*own) {
            PIN_GATE_NAME
        } else if let Some(script) = stamped.get(*own) {
            script
        } else if let Some(fixture) = fixtures.get(*own) {
            fixture
        } else if roots.contains(own) {
            continue;
        } else {
            "no route of the harness"
        };
        fail.push(format!(
            "  oracle-provenance-gate: STALE ROW  target/{own} of OWN_ROOTS -- {judge} answers \
             for it.\n    Fix: take the row out of the table."
        ));
    }

    let deferred = routes.iter().filter(|r| pinned.contains(&r.root)).count();
    let uncovered: Vec<&Route> = routes
        .iter()
        .filter(|r| {
            !r.reaches
                && !delegates.contains(&r.holder)
                && stamped.contains_key(&r.root)
                && !pinned.contains(&r.root)
        })
        .collect();
    let unmade: Vec<&Route> = routes
        .iter()
        .filter(|r| {
            !r.ensures
                && fixtures.contains_key(&r.root)
                && !stamped.contains_key(&r.root)
                && !pinned.contains(&r.root)
        })
        .collect();
    for r in &unmade {
        fail.push(format!(
            "  oracle-provenance-gate: UNCHECKED  {}:{} -- `{}` \
             resolves target/{}, which a fixture makes, without making it present.\n    \
             What is at the path is then whatever the last test to ask for it linked \
             there, or nothing.\n    \
             Fix: call `{}` in the function that names the path.",
            r.file, r.line, r.holder, r.root, ENSURE_FNS[0]
        ));
    }
    for r in &uncovered {
        fail.push(format!(
            "  oracle-provenance-gate: UNCHECKED  {}:{} -- `{}` \
             resolves target/{} without reaching a provenance assertion.\n    \
             The root is judged, so this is a ROUTE that skips the judgement: the \
             stamp is written and read, and this caller does not read it.\n    \
             Fix: resolve it through the resolver that grades the root, or call \
             `{}` here.",
            r.file, r.line, r.holder, r.root, ASSERT_FNS[0]
        ));
    }

    let in_checkout: Vec<&Route> = routes.iter().filter(|r| r.checkout).collect();
    for r in &in_checkout {
        fail.push(format!(
            "  oracle-provenance-gate: CHECKOUT   {}:{} -- `{}` \
             reads target/{} through project_root().\n    \
             An oracle is a product, and with WZ_ARTIFACT_ROOT set the provisioner \
             installs it under that root (scripts/lib/artifact-root.sh); this route \
             would read a checkout directory nobody wrote.\n    \
             Fix: resolve it with `artifact(\"target/{}…\")`.",
            r.file, r.line, r.holder, r.root, r.root
        ));
    }

    let lane_scoped: Vec<&str> = roots
        .iter()
        .copied()
        .filter(|r| pinned.contains(*r))
        .collect();
    let stamped_here = roots.iter().filter(|r| stamped.contains_key(**r)).count();
    let fixture_here = roots
        .iter()
        .filter(|r| {
            fixtures.contains_key(**r) && !stamped.contains_key(**r) && !pinned.contains(**r)
        })
        .count();
    report.out(format!(
        "  oracle-provenance-gate: {} resolved root(s) over {} route(s); \
         {} pin-gated, {stamped_here} stamped, {fixture_here} made by a fixture, \
         {} unchecked route(s), {} read from the checkout",
        roots.len(),
        routes.len(),
        lane_scoped.len(),
        uncovered.len() + unmade.len(),
        in_checkout.len()
    ));
    let named = if lane_scoped.is_empty() {
        "none".to_string()
    } else {
        lane_scoped.join(", ")
    };
    report.out(format!(
        "  oracle-provenance-gate: route check DEFERRED for {deferred} route(s) over \
         {} lane-scoped root(s) \
         ({named}) -- judged by \
         {PIN_GATE_NAME} in run-ci Layer C0 (unarmed) and Layer Z (--require)",
        lane_scoped.len()
    ));
    if !fail.is_empty() {
        report.out("");
        for line in &fail {
            report.out(line);
        }
        report.code = 1;
    }
    Ok(report)
}

/// One selftest fixture, as the script's `build` writes it.
struct Fixture {
    stamp_it: bool,
    route_checks: bool,
    install_prefix: &'static str,
    resolve: &'static str,
    clean_tests: bool,
}

const FIXTURE: Fixture = Fixture {
    stamp_it: true,
    route_checks: true,
    install_prefix: "$WZ_ARTIFACTS",
    resolve: "artifact(",
    clean_tests: false,
};

const PROBE: &str = "crates/wz-integration-tests/tests/probe.rs";
const PROVISIONER: &str = "scripts/build-fixture.sh";

fn build(f: &Fixture) -> BTreeMap<String, String> {
    let mut provisioner = "ROOT=x\nDECOY_DIR=\"$WZ_ARTIFACTS/target/decoy\"\n".to_string();
    provisioner.push_str("vendored_oracle_stamp_root \"$DECOY_DIR\" \"$tok\"\n");
    provisioner.push_str(&format!(
        "INSTALL_DIR=\"{}/target/zenoh-pico-cli\"\n",
        f.install_prefix
    ));
    if f.stamp_it {
        provisioner.push_str("vendored_oracle_stamp_root \"$INSTALL_DIR\" \"$tok\"\n");
    } else {
        provisioner.push_str("# stamp $INSTALL_DIR later, maybe\n");
    }
    let check = if f.route_checks {
        "        assert_oracle_provenance(&root, None, \"x\");\n"
    } else {
        ""
    };
    let lib = format!(
        "pub fn cli() -> PathBuf {{\n        let root = {}\"target/zenoh-pico-cli\");\n{check}        root\n}}\n",
        f.resolve
    );
    let probe = if f.clean_tests {
        "fn direct() -> u8 { 0 }\n".to_string()
    } else {
        format!(
            "fn direct() -> PathBuf {{\n    {}\"target/zenoh-pico-cli/x\")\n}}\n",
            f.resolve
        )
    };
    BTreeMap::from([
        (STAMP_LIB.to_string(), "# stub\n".to_string()),
        (
            PIN_GATE.to_string(),
            "import sys\nsys.exit(0)\n".to_string(),
        ),
        (PROVISIONER.to_string(), provisioner),
        (RESOLVER_LIB.to_string(), lib),
        (PROBE.to_string(), probe),
    ])
}

/// The selftest's pin gate, which judges nothing.
fn no_pinned_root(_: &Corpus) -> Result<BTreeSet<String>, String> {
    Ok(BTreeSet::new())
}

/// The selftest: what its runs printed and its failures, or the `SystemExit` a run raised
/// where the script lets it end the selftest.
fn selftest_run() -> Result<(Report, Vec<String>), String> {
    let mut printed = Report::default();
    let mut failures: Vec<String> = Vec::new();
    let mut verdict = |f: Fixture| -> Result<u8, String> {
        let report = run(&Corpus::in_memory(build(&f)), &no_pinned_root, &[])?;
        printed.stdout.push_str(&report.stdout);
        printed.stderr.push_str(&report.stderr);
        Ok(report.code)
    };
    if verdict(Fixture {
        stamp_it: false,
        ..FIXTURE
    })? == 0
    {
        failures.push("an oracle root with no mechanism was reported as covered".to_string());
    }
    if verdict(FIXTURE)? == 0 {
        failures
            .push("a fixture joining a judged root directly was reported as covered".to_string());
    }
    if verdict(Fixture {
        route_checks: false,
        ..FIXTURE
    })? == 0
    {
        failures.push("a resolver that never asserts was reported as covered".to_string());
    }
    if verdict(Fixture {
        clean_tests: true,
        install_prefix: "$ROOT",
        ..FIXTURE
    })? == 0
    {
        failures
            .push("a provisioner installing into the checkout was taken as the owner".to_string());
    }
    if verdict(Fixture {
        clean_tests: true,
        resolve: "project_root().join(",
        ..FIXTURE
    })? == 0
    {
        failures.push(
            "a resolver reading the oracle from the checkout was reported as covered".to_string(),
        );
    }
    for prefix in ["$WZ_ARTIFACTS", "${WZ_ARTIFACTS}"] {
        if verdict(Fixture {
            clean_tests: true,
            install_prefix: prefix,
            ..FIXTURE
        })? != 0
        {
            failures.push(format!(
                "a fully covered fixture owned through {prefix} was reported as failing"
            ));
        }
    }
    let mutations: [(&str, &str, &str); 2] = [
        ("no resolved roots", RESOLVER_LIB, "fn nothing() {}\n"),
        ("no provenance mechanisms", PROVISIONER, "ROOT=x\n"),
    ];
    for (label, path, text) in mutations {
        let mut files = build(&Fixture {
            clean_tests: true,
            ..FIXTURE
        });
        files.insert(path.to_string(), text.to_string());
        let outcome = run(&Corpus::in_memory(files), &no_pinned_root, &[]);
        if let Ok(report) = outcome {
            printed.stdout.push_str(&report.stdout);
            printed.stderr.push_str(&report.stderr);
            failures.push(format!("a fixture with {label} did not hard-fail"));
        }
    }
    Ok((printed, failures))
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree (default)"),
    Arg::flag(&["--selftest"], "selftest").help("drive the derivations against fixtures"),
])
.description("Every foreign-oracle root the test harness resolves must be judged by a provenance mechanism, and every route to one must reach that judgement.");

/// The gate.
pub struct OracleProvenance;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &OracleProvenance;

impl Gate for OracleProvenance {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify oracle_provenance_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("oracle-provenance-gate: FAIL -- {e}")),
        };
        run(corpus, &pin_gate_roots, &OWN_ROOTS).unwrap_or_else(Report::refused)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let (mut report, failures) = match selftest_run() {
            Ok(done) => done,
            Err(message) => return Report::refused(message),
        };
        if !failures.is_empty() {
            report.out("  oracle-provenance-gate: SELFTEST FAILED");
            for f in &failures {
                report.out(format!("    - {f}"));
            }
            report.code = 1;
            return report;
        }
        report.out(
            "  oracle-provenance-gate: selftest passed \
             (5 defect shapes, 2 population-zero refusals, 2 clean)",
        );
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build, no_pinned_root, pin_gate_roots, run, selftest_run, stamped_roots, Fixture, FIXTURE,
        FIXTURES, RESOLVER_LIB,
    };
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "oracle_provenance_gate");
    }

    #[test]
    fn oracle_provenance_gate_refuses_every_defect_shape_and_passes_the_clean_ones() {
        let (printed, failures) = selftest_run().unwrap();
        assert_eq!(failures, Vec::<String>::new());
        assert!(printed
            .stdout
            .contains("  oracle-provenance-gate: UNJUDGED   target/zenoh-pico-cli -- resolved"));
        assert!(printed.stdout.contains(
            "  oracle-provenance-gate: UNCHECKED  crates/wz-integration-tests/tests/probe.rs:2 -- `direct`"
        ));
    }

    #[test]
    fn oracle_provenance_gate_reports_a_clean_fixture_line_by_line() {
        let files = build(&Fixture {
            clean_tests: true,
            ..FIXTURE
        });
        let report = run(&Corpus::in_memory(files), &no_pinned_root, &[]).unwrap();
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "  oracle-provenance-gate: STAMPED    target/zenoh-pico-cli -- scripts/build-fixture.sh\n  \
             oracle-provenance-gate: 1 resolved root(s) over 1 route(s); 0 pin-gated, 1 stamped, 0 made by a fixture, \
             0 unchecked route(s), 0 read from the checkout\n  \
             oracle-provenance-gate: route check DEFERRED for 0 route(s) over 0 lane-scoped root(s) \
             (none) -- judged by oracle_pin_gate.py in run-ci Layer C0 (unarmed) and Layer Z (--require)\n"
        );
    }

    #[test]
    fn oracle_provenance_gate_asks_the_pin_gate_population_and_defers_its_routes() {
        let mut files = build(&FIXTURE);
        files.insert(
            "scripts/build-zenohd.sh".to_string(),
            "INSTALL_DIR=\"$WZ_ARTIFACTS/target/zenoh-pico-cli\"\n".to_string(),
        );
        let corpus = Corpus::in_memory(files);
        let pinned = pin_gate_roots(&corpus).unwrap();
        assert_eq!(pinned.into_iter().collect::<Vec<_>>(), ["zenoh-pico-cli"]);
        let report = run(&corpus, &pin_gate_roots, &[]).unwrap();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .contains("DEFERRED for 2 route(s) over 1 lane-scoped root(s) (zenoh-pico-cli)"));
        let without = Corpus::in_memory(build(&FIXTURE));
        let refusal = pin_gate_roots(&without).unwrap_err();
        assert!(refusal.ends_with("oracle-pin-gate: FAIL -- scripts/build-zenohd.sh is missing"));
    }

    /// A root a keyed fixture makes is judged by the store's key, and the function naming its path
    /// makes it present. Red when a root of a store that keys nothing, or one no fixture makes,
    /// reads as judged, or a route that does not make it present passes.
    #[test]
    fn oracle_provenance_gate_takes_a_keyed_fixture_made_where_its_path_is_named() {
        const DECL: &str = "schema = \"wz-fixtures/1\"\n[[fixture]]\nname = \"zc\"\n\
            products = [\"target/zc\", \"target/zc-ref/lib\"]\n[[fixture]]\nname = \"own\"\n\
            store = \"cargo\"\nproducts = [\"target/own\"]\n";
        let judged = |resolver: &str| {
            let mut files = build(&Fixture {
                clean_tests: true,
                ..FIXTURE
            });
            files.insert(FIXTURES.to_string(), DECL.to_string());
            let lib = files.get_mut(RESOLVER_LIB).expect("the resolver library");
            lib.push_str(resolver);
            run(&Corpus::in_memory(files), &no_pinned_root, &[]).unwrap()
        };
        let made = judged(
            "fn zc() -> PathBuf {\n    ensure_fixture(\"zc\");\n    artifact(\"target/zc-ref\")\n}\n",
        );
        assert_eq!(made.code, 0, "{}", made.stdout);
        assert!(made.stdout.contains(
            "  oracle-provenance-gate: FIXTURE    target/zc-ref -- zc of scripts/lib/fixtures.toml\n"
        ));
        assert!(made
            .stdout
            .contains("1 stamped, 1 made by a fixture, 0 unchecked"));
        let unmade = judged("fn zc() -> PathBuf {\n    artifact(\"target/zc\")\n}\n");
        assert_eq!(unmade.code, 1);
        assert!(unmade.stdout.contains(
            "UNCHECKED  crates/wz-integration-tests/src/lib.rs:7 -- `zc` resolves target/zc, which a fixture makes"
        ));
        let own = judged(
            "fn own() -> PathBuf {\n    ensure_fixture(\"own\");\n    artifact(\"target/own\")\n}\n",
        );
        assert_eq!(own.code, 1);
        assert!(own.stdout.contains("UNJUDGED   target/own --"));
    }

    /// A root of wz's own is told as one where its row names it, and only there: the same route with
    /// no row is unjudged, and a row no route resolves, or whose root a script stamps, is refused.
    #[test]
    fn oracle_provenance_gate_takes_wzs_own_root_by_its_row_alone() {
        let told = |own: &[(&str, &str)]| {
            let mut files = build(&Fixture {
                clean_tests: true,
                ..FIXTURE
            });
            let lib = files.get_mut(RESOLVER_LIB).expect("the resolver library");
            lib.push_str("fn demo() -> PathBuf {\n    artifact(\"target/debug/wz-ap-demo\")\n}\n");
            run(&Corpus::in_memory(files), &no_pinned_root, own).unwrap()
        };
        let named = told(&[("debug", "cargo's own")]);
        assert_eq!(named.code, 0, "{}", named.stdout);
        assert!(named
            .stdout
            .contains("  oracle-provenance-gate: OWN        target/debug -- cargo's own\n"));
        let unnamed = told(&[]);
        assert_eq!(unnamed.code, 1);
        assert!(unnamed.stdout.contains("UNJUDGED   target/debug --"));
        let unused = told(&[("debug", "cargo's own"), ("gone", "nothing")]);
        assert_eq!(unused.code, 1);
        assert!(unused
            .stdout
            .contains("STALE ROW  target/gone of OWN_ROOTS -- no route of the harness answers"));
        let stamped = told(&[("debug", "cargo's own"), ("zenoh-pico-cli", "an oracle")]);
        assert_eq!(stamped.code, 1);
        assert!(stamped.stdout.contains(
            "STALE ROW  target/zenoh-pico-cli of OWN_ROOTS -- scripts/build-fixture.sh answers"
        ));
    }

    #[test]
    fn oracle_provenance_gate_owns_a_root_only_through_the_stamped_variable() {
        let corpus = Corpus::in_memory([(
            "scripts/a.sh",
            "X=\"${WZ_X:-$WZ_ARTIFACTS/target/m}\"\nY=\"$WZ_ARTIFACTS/target/n\"\n\
             vendored_oracle_stamp_root \"${X}\" \"$t\"\n",
        )]);
        let found = stamped_roots(&corpus).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found["m"], "scripts/a.sh");
    }
}
