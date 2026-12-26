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
//! A build root outside the checkout is named by the tree it builds, never by the checkout's
//! path: one path holds many trees (every bx slot of a repository runs at the same path, and a
//! worktree changes branch in place), and cargo judges a path dependency fresh by times, so a root
//! keyed by the path keeps a build another tree made there. A shell line that pipes a checkout
//! path (`$repo_root`, `$(pwd)`, `--show-toplevel`) into a digest, and a Python `hashlib` call over
//! one (`ROOT`, `checkout`, `Path.cwd()`), are each a finding of the same kind;
//! `scripts/lib/tree_root.py` names a root by the tree.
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

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};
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
        "reaps the checkout's own target with cargo-sweep, whose stamp lives in the project directory; a developer's maintenance tool, never a lane",
    ),
    (
        "crates/wz-codegen-build/tests/system/files/provenance.rs",
        None,
        "builds a fake SCE workspace in a temporary directory, whose target/ is the fixture",
    ),
    (
        "crates/wz-cdylib-build/tests/link_place.rs",
        Some("ws.join(\"target\")"),
        "a scene's work tree in a temporary directory, whose target/ is the fixture the link rule names",
    ),
    (
        "scripts/run-ci.sh",
        Some("wz_packet_socket_system-[a-f0-9]+"),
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
    (
        "scripts/lib/zenoh_c_archive_arm.py",
        Some("== ROOT / \"target/zenoh-c"),
        "a selftest expectation: with no root set, the oracle's tree path is the checkout's; nothing is read or written there",
    ),
    (
        "scripts/size-explain.sh",
        Some("=(--artifact "),
        "names what bx brings back by its path in the checkout of the machine that ran it (bx --artifact), where the run under bx sets no root; the run itself writes under the root",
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
static SH_PATH_KEY_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"(?:\$\{?(?:ROOT|root|repo_root|REPO_ROOT|repo|PWD|tree|checkout)\}?["']?|\bpwd(?:\s+-[LP])?|--show-toplevel)\s*\)?["']?\s*\|\s*(?:sha(?:1|224|256|384|512)sum|md5sum|b2sum|cksum)\b"#,
        pyre::NONE,
    )
});
static PY_PATH_KEY_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bhashlib\.\w+\(\s*(?:(?:str|bytes|os\.fsencode)\(\s*)?(?:(?:ROOT|REPO|REPO_ROOT|CRATES|WORKSPACE|repo_root|checkout|root|repo|tree)\b|Path\.cwd\(\)|os\.getcwd\(\))",
        pyre::NONE,
    )
});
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

/// Every line of one file that keys a build root by the checkout's path.
fn path_keys_in(rel: &str, text: &str) -> Vec<String> {
    let re: &Re = if rel.ends_with(".sh") {
        &SH_PATH_KEY_RE
    } else if rel.ends_with(".py") {
        &PY_PATH_KEY_RE
    } else {
        return Vec::new();
    };
    code_lines(text, "#")
        .into_iter()
        .filter(|(_, line)| re.search(line).is_some())
        .map(|(n, line)| format!("{rel}:{n}: {}", py::strip(line)))
        .collect()
}

/// Whether the lint reads a file of this path.
fn read_here(rel: &str) -> bool {
    (rel.starts_with("scripts/") || rel.starts_with("crates/"))
        && !rel.starts_with("crates/target")
        && (rel.ends_with(".sh")
            || rel.ends_with(".py")
            || rel.ends_with(".rs")
            || rel == CARGO_SHIM)
}

/// The files the lint reads, in the corpus's order.
fn population(corpus: &Corpus) -> Vec<String> {
    corpus
        .entries_in(&[
            "scripts/**",
            "crates/**/*.sh",
            "crates/**/*.py",
            "crates/**/*.rs",
        ])
        .filter(|(rel, entry)| entry.is_blob() && read_here(rel))
        .map(|(rel, _)| rel.clone())
        .collect()
}

/// What the lint finds in some files.
#[derive(Default)]
struct Judged {
    /// The product paths named past the artifact root.
    violations: Vec<String>,
    /// The build roots keyed by the checkout's path.
    keyed: Vec<String>,
    /// The exemptions that excuse nothing.
    stale: Vec<String>,
}

/// What the lint finds in `files`, each read by `read`, and of the exemptions those that name a
/// file `asked` holds of.
fn judge(
    files: &[String],
    read: impl Fn(&str) -> Option<String>,
    exempt: &[Exemption],
    asked: impl Fn(&str) -> bool,
) -> Judged {
    let mut judged = Judged::default();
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
                None => judged.violations.push(finding),
            }
        }
        for finding in path_keys_in(rel, &text) {
            match excuse(exempt, rel, &finding) {
                Some(i) => {
                    used.insert(i);
                }
                None => judged.keyed.push(finding),
            }
        }
    }
    judged.stale = exempt
        .iter()
        .enumerate()
        .filter(|(i, (file, ..))| asked(file) && !used.contains(i))
        .map(|(_, (file, part, _))| match part {
            None => file.to_string(),
            Some(part) => format!("{file} ({})", py_str(part)),
        })
        .collect();
    judged
}

/// The text of a file of `corpus`, as Python reads one.
fn text_of(corpus: &Corpus, rel: &str) -> Option<String> {
    corpus.file(rel)?.text().ok().map(py::universal_newlines)
}

/// The path of this file, whose exemptions every file is held to.
const OWN: &str = "tools/wz-verify/wz-verify/src/gates/artifact_root_lint.rs";

/// What the lint finds in the moved files, and of the exemptions that name one: every file where
/// the exemptions moved.
fn changed(corpus: &Corpus, moved: &Moved, exempt: &[Exemption]) -> Vec<Found> {
    let all = moved.paths.contains(OWN);
    let asked = |rel: &str| all || moved.paths.contains(rel);
    let mut files = population(corpus);
    files.retain(|rel| asked(rel));
    let judged = judge(&files, |rel| text_of(corpus, rel), exempt, asked);
    let past =
        |f| format!("{f}: a product path past the artifact root (scripts/lib/artifact-root.sh)");
    let keyed =
        |f| format!("{f}: a build root keyed by the checkout's path (scripts/lib/tree_root.py)");
    let stale = |f| format!("the exemption of {f} excuses nothing; remove it");
    (judged.violations.into_iter().map(past))
        .chain(judged.keyed.into_iter().map(keyed))
        .chain(judged.stale.into_iter().map(stale))
        .map(Found::at_line)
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
    let Judged {
        violations,
        keyed,
        stale,
    } = judge(files, read, exempt, |_| true);
    if !violations.is_empty() || !keyed.is_empty() || !stale.is_empty() {
        for v in violations.iter().chain(&keyed) {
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
        if !keyed.is_empty() {
            report.out(format!(
                "artifact-root-lint: FAIL -- {} build root(s) keyed by the checkout's path. One \
                 path holds many trees and cargo judges freshness by times, so such a root keeps \
                 another tree's build; name it by the tree it builds (scripts/lib/tree_root.py)",
                keyed.len()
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
        "  artifact-root-lint: {} file(s) read, 0 product path past the artifact root, 0 build \
         root keyed by the checkout's path, {} exemption(s) each still excusing a use",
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
    let read = |rel: &str| text_of(corpus, rel);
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
    ("c.sh", "L=\"${RUNCI_LOG_DIR:-target/run-ci-logs}\"\n"),
    (
        "d.sh",
        "CARGO_TARGET_DIR=\"$repo_root/deploy/mcu-x/target-two\" cargo build\n",
    ),
    ("e.py", "P = ROOT / \"target\" / \"zenohd\"\n"),
    ("f.py", "C = pathlib.Path(\"target/release/x.so\")\n"),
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
    ("d.sh", "L=\"$(wz_artifact_dir target/run-ci-logs)\"\n"),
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

const KEYED_BAD: [(&str, &str); 5] = [
    (
        "k.sh",
        "key=\"$(printf '%s' \"$repo_root\" | sha256sum | cut -c1-12)\"\n",
    ),
    ("l.sh", "key=\"$(echo \"$(pwd -P)\" | md5sum)\"\n"),
    ("m.sh", "key=$(git rev-parse --show-toplevel | sha1sum)\n"),
    (
        "n.py",
        "key = hashlib.sha256(str(ROOT).encode()).hexdigest()[:12]\n",
    ),
    (
        "o.py",
        "key = hashlib.md5(os.fsencode(checkout)).hexdigest()\n",
    ),
];

const KEYED_GOOD: [(&str, &str); 3] = [
    (
        "k.sh",
        "root=\"$(python3 scripts/lib/tree_root.py --claim --base \"$base\" --tree \"$repo_root\")\"\nsum=\"$(sha256sum \"$tree/file\")\"\n",
    ),
    (
        "l.sh",
        "# key=\"$(printf '%s' \"$repo_root\" | sha256sum)\"\nfind . -print0 | xargs -0 sha256sum | sha256sum\n",
    ),
    (
        "n.py",
        "digest = hashlib.sha256(lock).hexdigest()\nh = hashlib.sha256(root_bytes)\n",
    ),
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
    for (rel, text) in KEYED_BAD {
        let caught = !path_keys_in(rel, text).is_empty();
        expect(
            &mut report,
            caught,
            format!("{rel} {} was not caught", py_str(py::strip(text))),
        );
    }
    for (rel, text) in KEYED_GOOD {
        let found = path_keys_in(rel, text);
        expect(
            &mut report,
            found.is_empty(),
            format!("{rel} {} was caught", py_str_list(&found)),
        );
    }
    let tree = [
        ("ok.sh", GOOD[0].1),
        ("bad.sh", BAD[0].1),
        ("keyed.sh", KEYED_BAD[0].1),
    ];
    let read = |rel: &str| {
        tree.iter()
            .find(|(name, _)| *name == rel)
            .map(|(_, t)| t.to_string())
    };
    let ok = vec!["ok.sh".to_string()];
    let both = vec!["ok.sh".to_string(), "bad.sh".to_string()];
    let keyed = vec!["ok.sh".to_string(), "keyed.sh".to_string()];
    // (population, floor, exemptions, exit code wanted, what a wrong code means)
    let runs: [(&[String], usize, Exemptions, u8, &str); 8] = [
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
        (&keyed, 1, Vec::new(), 1, "a root keyed by the path passed"),
        (
            &keyed,
            1,
            vec![(
                "keyed.sh",
                Some("$repo_root"),
                "a line-scoped test exemption",
            )],
            0,
            "a line exemption did not excuse a root keyed by the path",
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

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|rel| rel == OWN || read_here(rel));
        asked.then(|| Ok(changed(tree, moved, EXEMPT)))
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
    fn artifact_root_lint_answers_a_change_for_its_files_and_the_exemptions_that_name_them() {
        let past = "fn p() {\n    dir.join(\"target/release\");\n}\n";
        let tree = Corpus::in_memory([
            ("crates/a/src/lib.rs", past),
            ("crates/b/src/lib.rs", past),
            ("scripts/ok.sh", "true\n"),
        ]);
        let exempt: [Exemption; 2] = [
            ("crates/b/src/lib.rs", None, "a fixture"),
            ("scripts/ok.sh", Some("target"), "gone"),
        ];
        let said = |paths: &[&str]| -> Vec<String> {
            changed(&tree, &Moved::of(paths), &exempt)
                .into_iter()
                .map(|found| found.key)
                .collect()
        };
        // Red if a file that did not move is answered for, or a line is part of the key.
        assert_eq!(
            said(&["crates/a/src/lib.rs"]),
            ["crates/a/src/lib.rs: dir.join(\"target/release\");: a product path past the artifact root (scripts/lib/artifact-root.sh)"]
        );
        assert_eq!(said(&["crates/b/src/lib.rs"]), [""; 0]);
        // Red if an exemption outlives what it excused.
        assert_eq!(
            said(&["scripts/ok.sh"]),
            ["the exemption of scripts/ok.sh ('target') excuses nothing; remove it"]
        );
        // The exemptions themselves moved: every file is asked.
        assert_eq!(said(&[OWN]).len(), 2);
        assert!(GATE.change(&tree, &Moved::of(&["docs/a.md"])).is_none());
        assert!(GATE
            .change(&tree, &Moved::of(&["crates/c/src/lib.rs"]))
            .is_some());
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
    fn artifact_root_lint_refuses_a_root_keyed_by_the_checkout_path() {
        for (rel, text) in KEYED_BAD {
            assert!(!path_keys_in(rel, text).is_empty(), "{rel}");
            assert_eq!(findings_in(rel, text), Vec::<String>::new(), "{rel}");
        }
        for (rel, text) in KEYED_GOOD {
            assert_eq!(path_keys_in(rel, text), Vec::<String>::new(), "{rel}");
        }
        let files = vec!["keyed.sh".to_string()];
        let mut report = Report::default();
        let code = run(
            &files,
            |_| Some(KEYED_BAD[0].1.to_string()),
            1,
            &[],
            &mut report,
        );
        assert_eq!(code, 1, "{}", report.stdout);
        assert!(report
            .stdout
            .contains("artifact-root-lint: FAIL -- 1 build root(s) keyed by the checkout's path."));
        assert!(report
            .stdout
            .contains("  artifact-root-lint: keyed.sh:1: key="));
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
