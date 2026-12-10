// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `publish_selector_paths`: the registry of every fact the dissection's declared shape has
//! published to a selector, kept as the append-only ledger it is.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate's check as `scripts/wz-verify.sh
//! publish_selector_paths`, in place of its script. The script stays for `--append`, which writes
//! the ledger, and for its selftest.
//!
//! The port of `scripts/lib/publish_selector_paths.py`'s gate half, whose docstring (printed on a
//! usage error) states the modes: `--check <ref>` refuses a line `<ref>` published and this
//! tree lost or changed, `--selftest` checks the append and the comparison against fixtures. The
//! check the CI runs is `--check origin/main`. Its output is that script's, byte for byte, on a
//! tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. `--append <log>` writes the ledger, and a gate never writes the tree it judges: it stays
//!    with the Python script, and given here it exits 2 with one line saying so.
//! 2. `--check` reads this tree's ledger from the corpus (the work tree, as the Python reads the
//!    file); the ref's ledger is `git show <ref>:<ledger>`, as there.
//! 3. A ledger that is missing or not UTF-8 is refused with a `FAIL` line (exit 1), where the
//!    Python dies with a traceback (exit 1); so is a `git` that cannot be started.
//! 4. `git show`'s output is decoded with replacement, where the Python decodes it strictly.

use std::collections::BTreeSet;

use wz_corpus::{py, Corpus};

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates/wz-session-core/src/published_selector_paths.txt"],
    env: &[],
    outside: &[
        "the ledger as the ref the command line names holds it, through git",
        "the location of the tree",
    ],
};

const LEDGER_REL: &str = "crates/wz-session-core/src/published_selector_paths.txt";
const MARK: &str = "PUBLISH\t";
const KINDS: [&str; 9] = [
    "bits", "bytes", "flag", "label", "nested", "opaque", "text", "uint", "zid",
];
/// What `--append` is told: writing the ledger is the generator's, not the gate's.
const APPEND_STAYS: &str =
    "publish_selector_paths: --append stays with scripts/lib/publish_selector_paths.py";
/// The ref the CI checks against.
const CHECK_REF: &str = "origin/main";

const DOC: Docstring = r#"R4234 (no register item) -- the registry of every fact the dissection's
declared shape has published to a selector (`crates/wz-session-core/src/published_selector_paths.txt`), kept as
the append-only ledger it is.

    publish_selector_paths.py --append <log>    append the facts a test log names
    publish_selector_paths.py --check <ref>     refuse a line <ref> published and
                                                this tree lost or changed
    publish_selector_paths.py --selftest        check both against fixtures

## Why a ledger, and why this script

A path a selector names is a name a consumer keeps: in a saved selector, in the
`selector_path` of a document it stored. A fact once published (a path, the kind
it is read at, a word of a closed label) is therefore never taken back; a field
that moves is renamed (`dissect_schema::RENAMED`) and its former name still
resolves. The Rust test `dissect_schema::tests::every_published_fact_still_holds`
holds the shape to every line, and prints each fact the shape declares that is
not published yet as `PUBLISH\t<fact>`.

Two things the test cannot do are done here. It cannot WRITE the ledger (a test
does not edit the tree it tests), so `--append` reads those lines out of the
test's output and appends them, refusing anything that is not a fact line. And
it cannot see HISTORY: a commit that removes a line and the path together leaves
a ledger the test agrees with. `--check <ref>` compares the ledger with the one
`<ref>` holds and refuses every line that ref published and this tree does not
hold verbatim.

Exit codes: 0 pass; 1 the ledger lost a line, or a log line is not a fact; 2
usage.
"#;

/// The fact lines of a ledger: every line that is neither blank nor a comment.
pub fn facts(text: &str) -> Vec<&str> {
    py::splitlines(text)
        .into_iter()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// `<path>\t<kind>`, or `<path>\tlabel\t<word>`.
pub fn is_fact(line: &str) -> bool {
    let parts: Vec<&str> = line.split('\t').collect();
    if !matches!(parts.len(), 2 | 3) || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let (path, kind) = (parts[0], parts[1]);
    if !KINDS.contains(&kind) || path.split('.').any(str::is_empty) {
        return false;
    }
    parts.len() == 2 || kind == "label"
}

/// The facts a test log names after `PUBLISH\t`, in order, each once.
pub fn published_in(log: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for line in py::splitlines(log) {
        if let Some(fact) = line.strip_prefix(MARK) {
            if !out.contains(&fact) {
                out.push(fact);
            }
        }
    }
    out
}

/// The ledger with the log's new facts appended; the facts appended; the log lines refused.
pub fn append<'a>(ledger_text: &str, log: &'a str) -> (String, Vec<&'a str>, Vec<&'a str>) {
    let mut have: BTreeSet<String> = facts(ledger_text).into_iter().map(str::to_string).collect();
    let mut new = Vec::new();
    let mut refused = Vec::new();
    for fact in published_in(log) {
        if !is_fact(fact) {
            refused.push(fact);
        } else if have.insert(fact.to_string()) {
            new.push(fact);
        }
    }
    let mut text = ledger_text.to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for fact in &new {
        text.push_str(fact);
        text.push('\n');
    }
    (text, new, refused)
}

/// The fact lines `before` holds that `after` does not hold verbatim.
pub fn lost<'a>(before: &'a str, after: &str) -> Vec<&'a str> {
    let kept: BTreeSet<&str> = facts(after).into_iter().collect();
    facts(before)
        .into_iter()
        .filter(|fact| !kept.contains(fact))
        .collect()
}

/// The ledger as another ref of the repository holds it: history, not the tree.
const AT_REF: &str = "the ledger as the ref the command line names holds it, through git";

/// The ledger as `reference` holds it, None where that ref has none yet; Err when git cannot run.
fn ledger_at(cx: &Context, reference: &str) -> Result<Option<String>, String> {
    let spec = format!("{reference}:{LEDGER_REL}");
    let done = cx
        .tracer()
        .outside(AT_REF)
        .git_command(cx.root(), &["show", &spec])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git ({e})"))?;
    if !done.status.success() {
        return Ok(None);
    }
    Ok(Some(py::universal_newlines(&String::from_utf8_lossy(
        &done.stdout,
    ))))
}

/// This tree's ledger, as the corpus holds it.
fn ledger_now(corpus: &Corpus) -> Result<String, String> {
    match corpus.read(LEDGER_REL) {
        Ok(Some(bytes)) => std::str::from_utf8(bytes)
            .map(py::universal_newlines)
            .map_err(|e| format!("{LEDGER_REL} is not UTF-8 ({e})")),
        Ok(None) => Err(format!("{LEDGER_REL} is missing")),
        Err(e) => Err(e.to_string()),
    }
}

fn refuse(message: String) -> Report {
    Report::refused(format!("publish_selector_paths: FAIL -- {message}"))
}

/// The verdict of `--check <reference>` over the ledger the ref held and the one this tree holds.
pub fn judge(reference: &str, before: Option<&str>, now: &str) -> Report {
    let mut report = Report::default();
    let Some(before) = before else {
        report.out(format!(
            "publish_selector_paths: {reference} holds no ledger yet; nothing to keep"
        ));
        return report;
    };
    let gone = lost(before, now);
    if !gone.is_empty() {
        for fact in gone {
            report.err(format!(
                "publish_selector_paths: FAIL -- {reference} published {} and the ledger no longer holds it. A published fact is never taken back: rename the field (dissect_schema::RENAMED) instead.",
                py_str(fact)
            ));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "publish_selector_paths: every fact {reference} published is still published ({} then, {} now)",
        facts(before).len(),
        facts(now).len()
    ));
    report
}

fn check_ref(cx: &Context, reference: &str) -> Report {
    let before = match ledger_at(cx, reference) {
        Ok(before) => before,
        Err(message) => return refuse(message),
    };
    if before.is_none() {
        return judge(reference, None, "");
    }
    let now = match cx.corpus().map_err(|e| e.to_string()).and_then(ledger_now) {
        Ok(now) => now,
        Err(message) => return refuse(message),
    };
    judge(reference, before.as_deref(), &now)
}

/// The selftest's failed checks, in order.
fn selftest_failures() -> Vec<String> {
    let ledger = "# head\nPush\tnested\nPush.qos.priority\tlabel\tData\n";
    let log = "noise\nPUBLISH\tPush.put\tnested\nPUBLISH\tPush\tnested\nPUBLISH\tPush.put\tnested\nPUBLISH\tPush.x\tlabel\nPUBLISH\tPush.y\tuint\tw\n";
    let (text, new, refused) = append(ledger, log);
    let edited = ledger.replace("Data", "DataHigh");
    let checks: Vec<(bool, String)> = vec![
        (
            new == ["Push.put\tnested", "Push.x\tlabel"],
            format!("appended {}", py_str_list(&new)),
        ),
        (
            refused == ["Push.y\tuint\tw"],
            format!(
                "refused {}: a word is a label's alone",
                py_str_list(&refused)
            ),
        ),
        (
            text.starts_with(ledger),
            "the ledger's lines stay where they were".to_string(),
        ),
        (
            lost(ledger, &text).is_empty(),
            "an append loses nothing".to_string(),
        ),
        (
            lost(ledger, "# head\nPush\tnested\n") == ["Push.qos.priority\tlabel\tData"],
            "a removal is seen".to_string(),
        ),
        (
            lost(ledger, &edited) == ["Push.qos.priority\tlabel\tData"],
            "an edit is seen".to_string(),
        ),
        (
            is_fact("Push.x\tlabel"),
            "a label path alone is a fact".to_string(),
        ),
        (
            !is_fact("Push..x\tuint"),
            "an empty segment is not".to_string(),
        ),
        (
            !is_fact("Push.x\tnumber"),
            "an unknown kind is not".to_string(),
        ),
    ];
    checks
        .into_iter()
        .filter(|(ok, _)| !ok)
        .map(|(_, why)| why)
        .collect()
}

/// The gate.
pub struct PublishSelectorPaths;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PublishSelectorPaths;

impl Gate for PublishSelectorPaths {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/publish_selector_paths.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--check", CHECK_REF]
    }

    fn check(&self, cx: &Context) -> Report {
        check_ref(cx, CHECK_REF)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failed = selftest_failures();
        let mut report = Report::default();
        for why in &failed {
            report.err(format!("publish_selector_paths: selftest FAIL -- {why}"));
        }
        if !failed.is_empty() {
            report.code = 1;
            return report;
        }
        report.out("publish_selector_paths: selftest OK");
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [only] if only == "--selftest" => self.selftest(cx),
            [mode, ..] if mode == "--append" => {
                let mut report = Report::default();
                report.err(APPEND_STAYS);
                report.code = 2;
                report
            }
            [mode, reference] if mode == "--check" => check_ref(cx, reference),
            _ => {
                let mut report = Report::default();
                report.err(DOC);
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
        assert_eq!(super::GATE.name(), "publish_selector_paths");
    }

    #[test]
    fn publish_selector_paths_every_selftest_check_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn publish_selector_paths_judges_a_lost_fact_and_a_kept_ledger() {
        let before = "Push\tnested\nPush.x\tuint\n";
        let lost_one = judge("origin/main", Some(before), "Push\tnested\n");
        assert_eq!(lost_one.code, 1);
        assert_eq!(
            lost_one.stderr,
            "publish_selector_paths: FAIL -- origin/main published 'Push.x\\tuint' and the ledger no longer holds it. A published fact is never taken back: rename the field (dissect_schema::RENAMED) instead.\n"
        );
        let kept = judge(
            "origin/main",
            Some(before),
            "# c\nPush\tnested\nPush.x\tuint\nPush.y\tflag\n",
        );
        assert_eq!(
            (kept.code, kept.stdout.as_str()),
            (0, "publish_selector_paths: every fact origin/main published is still published (2 then, 3 now)\n")
        );
        let fresh = judge("v0", None, "");
        assert_eq!(
            fresh.stdout,
            "publish_selector_paths: v0 holds no ledger yet; nothing to keep\n"
        );
    }

    #[test]
    fn publish_selector_paths_leaves_append_to_the_python_script() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec!["--append", "log.txt"], vec!["--append"]] {
            let argv: Vec<String> = argv.into_iter().map(String::from).collect();
            let report = PublishSelectorPaths.main(&cx, &argv);
            assert_eq!(
                (report.code, report.stdout.as_str(), report.stderr.as_str()),
                (
                    2,
                    "",
                    "publish_selector_paths: --append stays with scripts/lib/publish_selector_paths.py\n"
                )
            );
        }
    }

    #[test]
    fn publish_selector_paths_prints_its_docstring_on_a_usage_error() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = PublishSelectorPaths.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .starts_with("R4234 (no register item) -- the registry"));
        assert!(report.stderr.ends_with("2\nusage.\n\n"));
    }
}
