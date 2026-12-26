// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `denied-term-lane`: a CI lane may not claim of itself a term the test it runs has denied of
//! itself.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! denied_term_lane_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A CI lane may not claim of itself a term the test it runs denies of itself. A denial is a test's
//! doc saying `not "<term>"` about itself, on a `#[test]` or `#[tokio::test]` function; a lane's
//! claim is the `#` comment block above its `layer_<name>()`, and its tests are read from the
//! `cargo test` invocations in its body. A pair exists when the lane's `-p` package is the test's,
//! the target kind agrees (`--lib` for `src/`, `--test <name>` for `tests/`) and the lane's filter,
//! if any, is a substring of the test's module path or name; a lane comment that spells a denied
//! term of a test it runs is a finding. Features are not modelled, which over-reaches rather than
//! under-reaches. The denials, the lanes, the invocations and the pairs are each a failure at zero.
//!
//! # Differences from the script
//! 1. The sources are the corpus's `.rs` files under `crates/` in byte order of their paths, as
//!    `git ls-files crates` lists them; a corpus that holds untracked files reads them too, and
//!    a path with whitespace is one path here where the script splits it.
//! 2. A missing `scripts/run-ci.sh` is a refusal on stderr, exit 1, where the script dies with a
//!    traceback (exit 1).
//! 3. A failing selftest check names the value it saw in Rust's `Debug` form, where the script
//!    uses Python's `repr`; the line before it and the verdict line are the same.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::{is_space, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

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

static DENY: LazyLock<Re> = LazyLock::new(|| Re::new(r#"not\s+"([^"]{3,60})""#, pyre::NONE));
static DOC: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s*///", pyre::NONE));
static ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s*#\[", pyre::NONE));
static FN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});
static LANE_HEAD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^layer_([a-z0-9_]+)\(\)\s*\{", pyre::NONE));
static LANE_REG: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*run_layer\s+([A-Za-z0-9]+)\s+layer_([a-z0-9_]+)",
        pyre::NONE,
    )
});
static CARGO_TEST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bcargo\s+test\b([^\n]*)", pyre::NONE));
static PKG: LazyLock<Re> = LazyLock::new(|| Re::new(r"-p\s+([A-Za-z0-9_-]+)", pyre::NONE));
static TARGET: LazyLock<Re> = LazyLock::new(|| Re::new(r"--test\s+([A-Za-z0-9_]+)", pyre::NONE));
static FILTER: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"--(?:lib|test\s+[A-Za-z0-9_]+)\s+((?!--)[A-Za-z0-9_:]+)",
        pyre::NONE,
    )
});
static PACKAGE_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*name\s*=\s*"([^"]+)""#, pyre::M));

/// A quoted self-denial on a test function.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Denial {
    file: String,
    line: usize,
    func: String,
    term: String,
    pkg: String,
    module: String,
    kind: String,
}

/// A `layer_*()` lane: the comment block above it, its body and its line.
#[derive(Clone, Debug)]
struct Lane {
    comment: String,
    body: String,
}

/// A `cargo test` invocation of a lane body.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Invocation {
    lane: String,
    pkg: String,
    lib: bool,
    test: Option<String>,
    filt: Option<String>,
}

fn lstrip(line: &str) -> &str {
    line.trim_start_matches(is_space)
}

/// Module path and cargo target kind for a test function in `path`.
fn target_of(path: &str, func: &str) -> (String, String) {
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(src) = parts.iter().position(|p| *p == "src") {
        let mut rel: Vec<String> = parts[src + 1..].iter().map(|p| p.to_string()).collect();
        if let Some(last) = rel.last_mut() {
            let keep = last.chars().count().saturating_sub(3);
            *last = last.chars().take(keep).collect();
        }
        while rel.last().is_some_and(|p| p == "mod" || p == "lib") {
            rel.pop();
        }
        rel.push("tests".to_string());
        rel.push(func.to_string());
        return (rel.join("::"), "lib".to_string());
    }
    let base = path.rsplit('/').next().unwrap_or(path);
    let keep = base.chars().count().saturating_sub(3);
    (func.to_string(), base.chars().take(keep).collect())
}

/// Quoted self-denials on test functions in one Rust source.
fn scan_denials(path: &str, text: &str, pkg: &str) -> Vec<Denial> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        if DOC.match_(lines[i]).is_none() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < lines.len() && (DOC.match_(lines[j]).is_some() || ATTR.match_(lines[j]).is_some())
        {
            j += 1;
        }
        let block = lines[i..j].join("\n");
        let sig = lines.get(j).copied().unwrap_or_default();
        if let Some(m) = FN.match_(sig) {
            if block.contains("#[test]") || block.contains("#[tokio::test]") {
                let func = m.g(1);
                for term in DENY.findall(&block) {
                    let (module, kind) = target_of(path, func);
                    out.push(Denial {
                        file: path.to_string(),
                        line: i + 1,
                        func: func.to_string(),
                        term,
                        pkg: pkg.to_string(),
                        module,
                        kind,
                    });
                }
            }
        }
        i = j;
    }
    out
}

/// Every `layer_*()` in first-definition order, a later definition of a name replacing the
/// earlier one in place, as a Python dict does.
fn scan_lanes(ci_text: &str) -> Vec<(String, Lane)> {
    let lines: Vec<&str> = ci_text.split('\n').collect();
    let mut lanes: Vec<(String, Lane)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let Some(m) = LANE_HEAD.match_(line) else {
            continue;
        };
        let mut comment: Vec<&str> = lines[..idx]
            .iter()
            .rev()
            .take_while(|l| lstrip(l).starts_with('#'))
            .copied()
            .collect();
        comment.reverse();
        let body: Vec<&str> = lines[idx + 1..]
            .iter()
            .take_while(|l| **l != "}")
            .copied()
            .collect();
        let lane = Lane {
            comment: comment.join("\n"),
            body: body.join("\n"),
        };
        let name = m.g(1).to_string();
        match lanes.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = lane,
            None => lanes.push((name, lane)),
        }
    }
    lanes
}

/// `lane name -> layer id`, from the `run_layer` registrations; a later one wins.
fn lane_ids(ci_text: &str) -> Vec<(String, String)> {
    let mut ids: Vec<(String, String)> = Vec::new();
    for line in ci_text.split('\n') {
        if let Some(m) = LANE_REG.match_(line) {
            let (id, name) = (m.g(1).to_string(), m.g(2).to_string());
            match ids.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = id,
                None => ids.push((name, id)),
            }
        }
    }
    ids
}

/// The `cargo test` invocations a lane body runs.
fn invocations(lane_name: &str, body: &str) -> Vec<Invocation> {
    let joined = body.replace("\\\n", " ");
    let mut out = Vec::new();
    for raw in joined.split('\n') {
        let stripped = lstrip(raw);
        if stripped.starts_with('#') || stripped.starts_with("`#") {
            continue;
        }
        for m in CARGO_TEST.finditer(raw) {
            let seg = m.g(1);
            let Some(pkg) = PKG.search(seg) else {
                continue;
            };
            out.push(Invocation {
                lane: lane_name.to_string(),
                pkg: pkg.g(1).to_string(),
                lib: seg.contains("--lib"),
                test: TARGET.search(seg).map(|t| t.g(1).to_string()),
                filt: FILTER.search(seg).map(|f| f.g(1).to_string()),
            });
        }
    }
    out
}

/// The `(denial, invocation)` pairs where the lane runs that test.
fn reach<'a>(denials: &'a [Denial], invs: &'a [Invocation]) -> Vec<(&'a Denial, &'a Invocation)> {
    let mut pairs = Vec::new();
    for d in denials {
        for iv in invs {
            if iv.pkg != d.pkg {
                continue;
            }
            if d.kind == "lib" {
                if !iv.lib {
                    continue;
                }
            } else if iv.test.as_deref() != Some(d.kind.as_str()) {
                continue;
            }
            if let Some(f) = &iv.filt {
                if !f.is_empty() && !d.module.contains(f.as_str()) && !d.func.contains(f.as_str()) {
                    continue;
                }
            }
            pairs.push((d, iv));
        }
    }
    pairs
}

/// A lane comment that spells a term a test it runs denies.
#[derive(Debug)]
struct Contradiction<'a> {
    lane: &'a str,
    term: &'a str,
    func: &'a str,
    file: &'a str,
    line: usize,
}

fn lane<'l>(lanes: &'l [(String, Lane)], name: &str) -> Option<&'l Lane> {
    lanes.iter().find(|(n, _)| n == name).map(|(_, l)| l)
}

fn contradictions<'a>(
    pairs: &[(&'a Denial, &'a Invocation)],
    lanes: &[(String, Lane)],
) -> Vec<Contradiction<'a>> {
    let mut bad = Vec::new();
    for (d, iv) in pairs {
        let comment = lane(lanes, &iv.lane)
            .map(|l| l.comment.to_lowercase())
            .unwrap_or_default();
        if comment.contains(&d.term.to_lowercase()) {
            bad.push(Contradiction {
                lane: &iv.lane,
                term: &d.term,
                func: &d.func,
                file: &d.file,
                line: d.line,
            });
        }
    }
    bad
}

/// The package name of the crate a `crates/<dir>/...` path is in: its manifest's first
/// `name = "..."`, else the directory.
fn package_of(corpus: &Corpus, path: &str, cache: &mut Vec<(String, String)>) -> String {
    let dir = path.split('/').nth(1).unwrap_or_default().to_string();
    if let Some((_, name)) = cache.iter().find(|(d, _)| *d == dir) {
        return name.clone();
    }
    let manifest = format!("crates/{dir}/Cargo.toml");
    let name = corpus
        .text(&manifest)
        .ok()
        .flatten()
        .and_then(|text| {
            PACKAGE_NAME
                .search(&universal_newlines(text))
                .map(|m| m.g(1).to_string())
        })
        .unwrap_or_else(|| dir.clone());
    cache.push((dir, name.clone()));
    name
}

fn population_failures(
    denials: &[Denial],
    lanes: &[(String, Lane)],
    invs: &[Invocation],
    pairs: &[(&Denial, &Invocation)],
) -> Vec<&'static str> {
    let mut out = Vec::new();
    if denials.is_empty() {
        out.push("no quoted self-denial found on any test function");
    }
    if lanes.is_empty() {
        out.push("no `layer_*()` lane parsed out of run-ci.sh");
    }
    if invs.is_empty() {
        out.push("no `cargo test` invocation parsed out of any lane body");
    }
    if pairs.is_empty() {
        out.push("no lane runs any test that denies a term about itself");
    }
    out
}

fn all_invocations(lanes: &[(String, Lane)]) -> Vec<Invocation> {
    lanes
        .iter()
        .flat_map(|(name, lane)| invocations(name, &lane.body))
        .collect()
}

fn check(corpus: &Corpus) -> Report {
    let mut paths: Vec<&str> = corpus
        .files_in(&["crates/**/*.rs"])
        .map(|f| f.path())
        .filter(|p| p.starts_with("crates/") && p.ends_with(".rs"))
        .collect();
    paths.sort_unstable();
    let mut cache = Vec::new();
    let mut denials = Vec::new();
    for path in paths {
        let text = match corpus.text(path) {
            Ok(text) => universal_newlines(text.unwrap_or_default()),
            Err(e) => return Report::refused(format!("denied-term-lane: {path}: {e}")),
        };
        let pkg = package_of(corpus, path, &mut cache);
        denials.extend(scan_denials(path, &text, &pkg));
    }
    let ci = match corpus.text("scripts/run-ci.sh") {
        Ok(Some(text)) => universal_newlines(text),
        Ok(None) => {
            return Report::refused(
                "denied-term-lane: scripts/run-ci.sh: No such file or directory",
            )
        }
        Err(e) => return Report::refused(format!("denied-term-lane: scripts/run-ci.sh: {e}")),
    };
    let lanes = scan_lanes(&ci);
    let ids = lane_ids(&ci);
    let invs = all_invocations(&lanes);
    let pairs = reach(&denials, &invs);

    let mut report = Report::default();
    let tests: BTreeSet<&str> = pairs.iter().map(|(d, _)| d.func.as_str()).collect();
    report.out(format!(
        "denied-term-lane: {} denial(s) on test fns / {} lane(s) / {} cargo-test invocation(s) \
         / {} reached pair(s) over {} test(s)",
        denials.len(),
        lanes.len(),
        invs.len(),
        pairs.len(),
        tests.len()
    ));
    let floor = population_failures(&denials, &lanes, &invs, &pairs);
    for f in &floor {
        report.out(format!("denied-term-lane: POPULATION FAIL -- {f}"));
    }
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    for b in contradictions(&pairs, &lanes) {
        if !seen.insert((b.lane, b.term)) {
            continue;
        }
        let id = ids
            .iter()
            .find(|(n, _)| n == b.lane)
            .map_or(b.lane, |(_, id)| id.as_str());
        report.out(format!(
            "denied-term-lane: FAIL -- lane {id} (layer_{}) claims a term that {} denies of \
             itself",
            b.lane, b.func
        ));
        report.out(format!("    the denial: {}:{}", b.file, b.line));
        report.out(
            "    reword the lane comment; do not quote the denied phrase, because a quotation of \
             it is still an occurrence of it",
        );
    }
    if !floor.is_empty() || !seen.is_empty() {
        report.code = 1;
        return report;
    }
    report.out("denied-term-lane: OK");
    report
}

// ---- the selftest ----------------------------------------------------------------------------

const FIXTURE_RUST: &str = "#[cfg(test)]
mod tests {
    /// The dispatch never leaves the process, so this is
    /// \"in-process handoff\", not \"sealed-envelope\".
    #[test]
    fn a_handoff_recovers_what_it_stored() {}

    /// An ordinary test with nothing denied.
    #[test]
    fn an_ordinary_test() {}
}";

const FIXTURE_CI: &str = "# Layer Q1 \u{2014} the honest one
# It runs the handoff test and describes it as an in-process handoff.
layer_q1_honest() {
    cargo test -p wz-fixture --lib a_handoff --quiet
}

# Layer Q2 \u{2014} the overstating one
# This lane calls the same test a sealed-envelope proof.
layer_q2_overstating() {
    cargo test -p wz-fixture --lib a_handoff --quiet
}

# Layer Q3 \u{2014} spells the term but runs another package
# A sealed-envelope claim about something else entirely.
layer_q3_elsewhere() {
    cargo test -p wz-other --lib a_handoff --quiet
}
run_layer Q1 layer_q1_honest
run_layer Q2 layer_q2_overstating
run_layer Q3 layer_q3_elsewhere";

const FIXTURE_PATH: &str = "crates/wz-fixture/src/handoff.rs";

/// Both verdicts, driven through the functions the real run uses: the failures it finds.
fn selftest_failures() -> Vec<String> {
    let mut fails = Vec::new();
    let dn = scan_denials(FIXTURE_PATH, FIXTURE_RUST, "wz-fixture");
    if dn.len() != 1 || dn[0].term != "sealed-envelope" {
        fails.push(format!(
            "scan_denials did not find exactly the one denied term: {dn:?}"
        ));
    }
    if let Some(first) = dn.first() {
        if first.module != "handoff::tests::a_handoff_recovers_what_it_stored" {
            fails.push(format!("module path wrong: {:?}", first.module));
        }
    }

    let lanes = scan_lanes(FIXTURE_CI);
    let names: BTreeSet<&str> = lanes.iter().map(|(n, _)| n.as_str()).collect();
    if names != BTreeSet::from(["q1_honest", "q2_overstating", "q3_elsewhere"]) {
        fails.push(format!("scan_lanes found {:?}", names));
    }
    let invs = all_invocations(&lanes);
    if invs.len() != 3 {
        fails.push(format!("expected 3 invocations, got {invs:?}"));
    }

    let pairs = reach(&dn, &invs);
    let reached: BTreeSet<&str> = pairs.iter().map(|(_, iv)| iv.lane.as_str()).collect();
    if reached.iter().copied().collect::<Vec<_>>() != ["q1_honest", "q2_overstating"] {
        fails.push(format!("reach should skip the other package: {reached:?}"));
    }

    let mut flagged: Vec<&str> = contradictions(&pairs, &lanes)
        .iter()
        .map(|b| b.lane)
        .collect();
    flagged.sort_unstable();
    if flagged != ["q2_overstating"] {
        fails.push(format!(
            "the overstating lane alone must be flagged, got {flagged:?}"
        ));
    }

    let without = FIXTURE_RUST.replace(", not \"sealed-envelope\"", "");
    let dn2 = scan_denials(FIXTURE_PATH, &without, "wz-fixture");
    if !contradictions(&reach(&dn2, &invs), &lanes).is_empty() {
        fails.push("a lane was flagged with no denial to flag it against".to_string());
    }

    let floors = [
        ("denials", population_failures(&[], &lanes, &invs, &pairs)),
        ("lanes", population_failures(&dn, &[], &invs, &pairs)),
        ("invocations", population_failures(&dn, &lanes, &[], &pairs)),
        ("pairs", population_failures(&dn, &lanes, &invs, &[])),
    ];
    for (name, msgs) in floors {
        if msgs.len() != 1 {
            fails.push(format!("the {name} floor did not fire alone: {msgs:?}"));
        }
    }
    if !population_failures(&dn, &lanes, &invs, &pairs).is_empty() {
        fails.push("a fully populated run tripped a floor".to_string());
    }
    fails
}

fn selftest() -> Report {
    let mut report = Report::default();
    let fails = selftest_failures();
    for f in &fails {
        report.err(format!("denied-term-lane selftest: {f}"));
    }
    let verdict = if fails.is_empty() { "PASS" } else { "FAIL" };
    report.out(format!("denied-term-lane: selftest {verdict}"));
    report.code = u8::from(!fails.is_empty());
    report
}

/// The gate.
pub struct DeniedTermLaneGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DeniedTermLaneGate;

impl Gate for DeniedTermLaneGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify denied_term_lane_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("denied-term-lane: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: `--selftest` anywhere in it, else the check, whatever else it holds.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "denied_term_lane_gate");
    }

    #[test]
    fn denied_term_lane_gate_selftest_passes() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let report = selftest();
        assert_eq!(
            (report.code, report.stdout.as_str(), report.stderr.as_str()),
            (0, "denied-term-lane: selftest PASS\n", "")
        );
    }

    #[test]
    fn denied_term_lane_gate_names_a_test_target_by_its_file() {
        assert_eq!(
            target_of("crates/a/tests/e2e.rs", "t"),
            ("t".to_string(), "e2e".to_string())
        );
        assert_eq!(
            target_of("crates/a/src/x/mod.rs", "t"),
            ("x::tests::t".to_string(), "lib".to_string())
        );
    }

    #[test]
    fn denied_term_lane_gate_joins_continuations_and_skips_comments() {
        let body =
            "    cargo test \\\n -p wz-a --test e2e only_this\n    # cargo test -p wz-b --lib";
        let invs = invocations("x", body);
        assert_eq!(
            invs,
            vec![Invocation {
                lane: "x".to_string(),
                pkg: "wz-a".to_string(),
                lib: false,
                test: Some("e2e".to_string()),
                filt: Some("only_this".to_string()),
            }]
        );
    }

    #[test]
    fn denied_term_lane_gate_flags_a_lane_over_a_corpus() {
        let corpus = Corpus::in_memory([
            (
                "crates/wz-fixture/Cargo.toml",
                "[package]\nname = \"wz-fixture\"\n",
            ),
            (FIXTURE_PATH, FIXTURE_RUST),
            ("scripts/run-ci.sh", FIXTURE_CI),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1, "{}", report.stdout);
        assert!(report
            .stdout
            .contains("FAIL -- lane Q2 (layer_q2_overstating) claims a term"));
        assert!(report
            .stdout
            .contains("the denial: crates/wz-fixture/src/handoff.rs:3"));
    }
}
