// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `artifact-root-lint`: a product path is named through the artifact root, never past it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! artifact_root_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A product path is named through the artifact root, so that with `WZ_ARTIFACT_ROOT` set nothing
//! is written into the checkout and nothing is read from a directory nobody wrote. Tracked shell,
//! Python and Rust files are read with comment lines left out: a shell product path rooted at the
//! checkout through a variable or written as a relative product word, a Python join rooted at the
//! checkout or a `Path("target/...")` literal, and a Rust `.join`/`.push` of a target directory off
//! the artifact helpers are each a finding unless the line is listed with its reason.
//!
//! # Differences from the script
//!
//! 1. The population is what the corpus lists under `scripts/` and `crates/` (README, case 12);
//!    Python reads `git ls-files -- scripts crates`, tracked only.
//! 2. The selftest's fixture tree is texts in memory, and its exemption table is handed to
//!    `run` where Python swaps the module's list in place; what each run prints is the same.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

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

/// (file, line substring or none for the whole file, reason). Each must still excuse a finding.
type Exemption = (&'static str, Option<&'static str>, &'static str);
type Exemptions = Vec<Exemption>;

const EXEMPT: &[Exemption] = &[
    (
        "scripts/sweep-target.sh",
        None,
        "reaps the checkout's own crates/target with cargo-sweep, whose stamp lives in the project directory; a developer's maintenance tool, never a lane",
    ),
    (
        "crates/wz-codegen-build/tests/provenance.rs",
        None,
        "builds a fake SCE workspace in a temporary directory, whose target/ is the fixture",
    ),
    (
        "scripts/run-ci.sh",
        Some("wz_packet_socket-[a-f0-9]+"),
        "parses cargo's own output for the test executable's name by its suffix, which is the same under a root; the next line puts the root in front of it",
    ),
    (
        "scripts/lib/abi_stamp_gate.py",
        Some("profile_of("),
        "a selftest input: profile_of() parses a path's SHAPE, nothing is read",
    ),
    (
        "scripts/lib/capi_c_abi_pin.py",
        Some("profile_of("),
        "a selftest input: profile_of() parses a path's SHAPE, nothing is read",
    ),
];

/// The fewest files the population may hold before the lint refuses to grade.
const POPULATION_FLOOR: usize = 400;
const CARGO_SHIM: &str = "scripts/lib/artifact-root-bin/cargo";

static SH_VAR_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\$\{?(?:ROOT|root|repo_root|REPO_ROOT|repo|PWD)\}?/(?:crates/|deploy/[A-Za-z0-9._-]+/)?target(?:/|-[A-Za-z0-9]|\b)",
        pyre::NONE,
    )
});
static SH_REL_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"(?:^|(?<!-f)[\s"'=(:]|:-)(?:\./)?(?:(?:crates/|deploy/[A-Za-z0-9._-]+/)target(?:/|-[A-Za-z0-9])|target/)"#,
        pyre::NONE,
    )
});
static PY_JOIN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\b(?:ROOT|REPO|REPO_ROOT|CRATES|WORKSPACE)\s*/\s*["'](?:crates/)?target\b"#,
        pyre::NONE,
    )
});
static PY_PATH_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"Path\(\s*["'](?:\./)?(?:crates/)?target\b"#, pyre::NONE));
static RS_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\.(?:join|push)\(\s*"(?:\.\./)*(?:crates/)?target(?:/|")"#,
        pyre::NONE,
    )
});

/// The index of the exemption that excuses this finding, if one does.
fn excuse(exempt: &[Exemption], rel: &str, line: &str) -> Option<usize> {
    exempt
        .iter()
        .position(|(file, part, _)| *file == rel && part.is_none_or(|p| line.contains(p)))
}

/// Lines that are not whole-line comments, numbered from 1.
fn code_lines<'t>(text: &'t str, comment: &str) -> Vec<(usize, &'t str)> {
    py::splitlines(text)
        .into_iter()
        .enumerate()
        .filter(|(_, line)| {
            let stripped = py::lstrip(line);
            !(stripped.is_empty()
                || stripped.starts_with(comment)
                || (comment == "//" && (stripped.starts_with('*') || stripped.starts_with("/*"))))
        })
        .map(|(i, line)| (i + 1, line))
        .collect()
}

/// Every line of one file that names a product path past the rule.
fn findings_in(rel: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let shown = |n: usize, line: &str| format!("{rel}:{n}: {}", py::strip(line));
    if rel.ends_with(".sh") || rel == CARGO_SHIM {
        for (n, line) in code_lines(text, "#") {
            if SH_VAR_RE.search(line).is_some()
                || (SH_REL_RE.search(line).is_some() && !line.contains("wz_artifact_dir"))
            {
                found.push(shown(n, line));
            }
        }
    } else if rel.ends_with(".py") {
        for (n, line) in code_lines(text, "#") {
            if PY_JOIN_RE.search(line).is_some() || PY_PATH_RE.search(line).is_some() {
                found.push(shown(n, line));
            }
        }
    } else if rel.ends_with(".rs") {
        for (n, line) in code_lines(text, "//") {
            if RS_RE.search(line).is_some() && !line.contains("artifact") {
                found.push(shown(n, line));
            }
        }
    }
    found
}

/// The files the lint reads, in the corpus's order.
fn population(corpus: &Corpus) -> Vec<String> {
    corpus
        .entries()
        .iter()
        .filter(|(rel, entry)| {
            entry.is_blob()
                && (rel.starts_with("scripts/") || rel.starts_with("crates/"))
                && !rel.starts_with("crates/target")
                && (rel.ends_with(".sh")
                    || rel.ends_with(".py")
                    || rel.ends_with(".rs")
                    || *rel == CARGO_SHIM)
        })
        .map(|(rel, _)| rel.clone())
        .collect()
}

/// The lint over `files`, each read by `read` (none where Python's read raises), its lines
/// written to `report`; the exit code.
fn run(
    files: &[String],
    read: impl Fn(&str) -> Option<String>,
    floor: usize,
    exempt: &[Exemption],
    report: &mut Report,
) -> u8 {
    if files.len() < floor {
        report.out(format!(
            "artifact-root-lint: FAIL -- {} file(s) read, under the floor of {floor}; a lint that \
             read nothing must not pass",
            files.len()
        ));
        return 1;
    }
    let mut violations = Vec::new();
    let mut used = std::collections::BTreeSet::new();
    for rel in files {
        let Some(text) = read(rel) else {
            continue;
        };
        for finding in findings_in(rel, &text) {
            match excuse(exempt, rel, &finding) {
                Some(i) => {
                    used.insert(i);
                }
                None => violations.push(finding),
            }
        }
    }
    let stale: Vec<String> = exempt
        .iter()
        .enumerate()
        .filter(|(i, _)| !used.contains(i))
        .map(|(_, (file, part, _))| match part {
            None => file.to_string(),
            Some(part) => format!("{file} ({})", py_str(part)),
        })
        .collect();
    if !violations.is_empty() || !stale.is_empty() {
        for v in &violations {
            report.out(format!("  artifact-root-lint: {v}"));
        }
        if !violations.is_empty() {
            report.out(format!(
                "artifact-root-lint: FAIL -- {} product path(s) named past the artifact root. \
                 Spell them `$WZ_ARTIFACTS/<rel>` or `wz_artifact_dir` (shell), \
                 `artifact(\"<rel>\")` (Python, scripts/lib/artifact_root.py), \
                 `wz_codegen_build::artifact` (Rust); see scripts/lib/artifact-root.sh",
                violations.len()
            ));
        }
        for rel in stale {
            report.out(format!(
                "artifact-root-lint: FAIL -- the exemption of {rel} excuses nothing; remove it"
            ));
        }
        return 1;
    }
    report.out(format!(
        "  artifact-root-lint: {} file(s) read, 0 product path past the artifact root, {} \
         exemption(s) each still excusing a use",
        files.len(),
        exempt.len()
    ));
    0
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let files = population(corpus);
    let read = |rel: &str| {
        let file = corpus.file(rel)?;
        file.text().ok().map(py::universal_newlines)
    };
    let mut report = Report::default();
    report.code = run(&files, read, POPULATION_FLOOR, EXEMPT, &mut report);
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const BAD: [(&str, &str); 8] = [
    ("a.sh", "X=\"$ROOT/target/zenohd\"\n"),
    (
        "b.sh",
        "if [[ -x target/zenoh-pico-cli/z_put ]]; then :; fi\n",
    ),
    (
        "c.sh",
        "L=\"${RUNCI_LOG_DIR:-crates/target/run-ci-logs}\"\n",
    ),
    (
        "d.sh",
        "CARGO_TARGET_DIR=\"$repo_root/deploy/mcu-x/target-two\" cargo build\n",
    ),
    ("e.py", "P = ROOT / \"target\" / \"zenohd\"\n"),
    ("f.py", "C = pathlib.Path(\"crates/target/release/x.so\")\n"),
    (
        "g.rs",
        "let p = project_root().join(\"target/zenohd/zenohd\");\n",
    ),
    (
        "h.rs",
        "let p = dir.join(\"../../target/zenohd/zenohd\");\n",
    ),
];

const GOOD: [(&str, &str); 7] = [
    ("a.sh", "X=\"$WZ_ARTIFACTS/target/zenohd\"\n# Y=\"$ROOT/target/zenohd\"\n"),
    ("b.sh", "cargo build --target-dir \"$WZ_ARTIFACTS/target/x\" --target thumbv7m\n"),
    (
        "c.sh",
        "git status --porcelain -- . \":(exclude)target\"\nfind . -not -path \"*/target/*\"\n",
    ),
    ("d.sh", "L=\"$(wz_artifact_dir crates/target/run-ci-logs)\"\n"),
    (
        "e.py",
        "P = artifact(\"target/zenohd\")\nif \"target\" in rel.parts: pass\nK = \"target/zenohd\"\n",
    ),
    (
        "g.rs",
        "let p = artifact(\"target/zenohd/zenohd\");\nlet q = artifact_dir(w).join(\"target/release\");\n",
    ),
    ("h.rs", "// let p = project_root().join(\"target/zenohd\");\n"),
];

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    let mut expect = |report: &mut Report, ok: bool, what: String| {
        if !ok {
            failures += 1;
            report.out(format!("artifact-root-lint selftest FAIL: {what}"));
        }
    };
    for (rel, text) in BAD {
        let caught = !findings_in(rel, text).is_empty();
        expect(
            &mut report,
            caught,
            format!("{rel} {} was not caught", py_str(py::strip(text))),
        );
    }
    for (rel, text) in GOOD {
        let found = findings_in(rel, text);
        expect(
            &mut report,
            found.is_empty(),
            format!("{rel} {} was caught", py_str_list(&found)),
        );
    }
    let tree = [("ok.sh", GOOD[0].1), ("bad.sh", BAD[0].1)];
    let read = |rel: &str| {
        tree.iter()
            .find(|(name, _)| *name == rel)
            .map(|(_, t)| t.to_string())
    };
    let ok = vec!["ok.sh".to_string()];
    let both = vec!["ok.sh".to_string(), "bad.sh".to_string()];
    // (population, floor, exemptions, exit code wanted, what a wrong code means)
    let runs: [(&[String], usize, Exemptions, u8, &str); 6] = [
        (&ok, 2, Vec::new(), 1, "a population under the floor passed"),
        (
            &ok,
            1,
            vec![("ok.sh", None, "a test exemption")],
            1,
            "an exemption that excuses nothing passed",
        ),
        (&both, 1, Vec::new(), 1, "a violation passed"),
        (&ok, 1, Vec::new(), 0, "a clean population failed"),
        (
            &both,
            1,
            vec![(
                "bad.sh",
                Some("$ROOT/target"),
                "a line-scoped test exemption",
            )],
            0,
            "a line exemption did not excuse",
        ),
        (
            &both,
            1,
            vec![(
                "bad.sh",
                Some("something else"),
                "a line exemption for another line",
            )],
            1,
            "a line exemption excused all",
        ),
    ];
    for (files, floor, exempt, want, what) in runs {
        let code = run(files, read, floor, &exempt, &mut report);
        expect(&mut report, code == want, what.to_string());
    }
    if failures > 0 {
        report.code = 1;
        return report;
    }
    report.out("artifact-root-lint selftest: ok");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ArtifactRootLint;

/// The gate.
pub struct ArtifactRootLint;

impl Gate for ArtifactRootLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify artifact_root_lint")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [] => check(cx),
            _ => {
                let mut report = Report::default();
                report.err("usage: wz-verify artifact_root_lint [--selftest]");
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "artifact_root_lint");
    }

    #[test]
    fn artifact_root_lint_selftest_prints_what_each_run_prints() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        let want = [
            "artifact-root-lint: FAIL -- 1 file(s) read, under the floor of 2; a lint that read nothing must not pass",
            "artifact-root-lint: FAIL -- the exemption of ok.sh excuses nothing; remove it",
            "  artifact-root-lint: bad.sh:1: X=\"$ROOT/target/zenohd\"",
        ];
        for line in want {
            assert!(report.stdout.contains(line), "{line}\n{}", report.stdout);
        }
        assert!(report.stdout.contains(
            "artifact-root-lint: FAIL -- the exemption of bad.sh ('something else') excuses nothing; remove it"
        ));
        assert!(report.stdout.ends_with("artifact-root-lint selftest: ok\n"));
    }

    #[test]
    fn artifact_root_lint_catches_each_bad_spelling_and_spares_each_good_one() {
        for (rel, text) in BAD {
            assert!(!findings_in(rel, text).is_empty(), "{rel}");
        }
        for (rel, text) in GOOD {
            assert_eq!(findings_in(rel, text), Vec::<String>::new(), "{rel}");
        }
    }

    #[test]
    fn artifact_root_lint_takes_no_argument_but_the_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = ArtifactRootLint.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify artifact_root_lint [--selftest]\n"
        );
    }
}
