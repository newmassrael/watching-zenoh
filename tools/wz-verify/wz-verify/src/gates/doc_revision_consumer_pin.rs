// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `doc-revision-consumer-pin`: every document revision the C consumer
//! (`crates/wz-capi-dissect/tests/c_abi_consumer.c`) pins is the newest one
//! `doc_revision::DOCUMENT_HISTORY` declares, every stale pin reported in one run, and an empty
//! population on either side a failure.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! doc_revision_consumer_pin`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. No argument is the check,
//! `--selftest` alone the selftest, anything else refused with exit 2; each prints what the script
//! printed, on the same streams, with the same exit codes.
//!
//! # The rule
//!
//! Every document revision the C consumer `crates/wz-capi-dissect/tests/c_abi_consumer.c` pins must
//! be the newest one `doc_revision::DOCUMENT_HISTORY` declares for that document. The revision
//! lives in two crates, and the one that moves it is not the one that fails, so `cargo test -p
//! wz-capture` cannot see a stale pin. Every row is checked and every stale pin reported in one
//! run, since the C loop stops at its first. An empty population on either side is a failure, and
//! the counts are printed.
//!
//! # Differences from the script
//!
//! 1. The two files are read from the corpus, not the disk; one the corpus does not have is the
//!    `FileNotFoundError` line the script's traceback ends with, on stderr, exit 1, and a tree
//!    the corpus cannot read is `doc-revision-consumer-pin: FAIL -- the tree cannot be read:
//!    <error>`, on stderr, exit 1. A file that is not UTF-8 is read with replacement characters.
//! 2. The selftest's fixtures are in memory, and a stale pin there names the consumer as
//!    `c_abi_consumer.c`, where the script names the temporary file it wrote (a path that differs
//!    on every run).
//! 3. A revision or index that does not fit in 64 bits is refused as
//!    `doc-revision-consumer-pin: FAIL -- `<digits>` is not a number this gate can read.`, where
//!    Python's integers have no bound.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-capi-dissect/tests/c_abi_consumer.c",
        "crates/wz-capture/src/doc_revision.rs",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const SSOT: &str = "crates/wz-capture/src/doc_revision.rs";
const CONSUMER: &str = "crates/wz-capi-dissect/tests/c_abi_consumer.c";
const HISTORY_OPEN: &str = "pub const DOCUMENT_HISTORY: &[DocumentShape] = &[";

static NAME_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^pub const ([A-Z0-9_]+): &str = "([a-z0-9_]+)";"#,
        pyre::M,
    )
});
static DOCUMENT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s+document: ([A-Z0-9_]+),\s*$", pyre::NONE));
static REVISION: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s+revision: (\d+),\s*$", pyre::NONE));
static PIN_NAME: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"revisioned\[(\d+)\]\.name\s*=\s*"([a-z0-9_]+)";"#,
        pyre::NONE,
    )
});
static PIN_REVISION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"revisioned\[(\d+)\]\.revision\s*=\s*(\d+);", pyre::NONE));

/// `int(digits)`, or the refusal of a number past 64 bits.
fn number(digits: &str) -> Result<u64, String> {
    digits
        .parse()
        .map_err(|_| format!("`{digits}` is not a number this gate can read."))
}

/// `document name -> the newest revision DOCUMENT_HISTORY declares for it`, scoped to the array
/// so a per-family `Shape` row cannot set a document's ceiling; the `fail` message otherwise.
fn newest_revisions(src: &str) -> Result<BTreeMap<String, u64>, String> {
    let names: BTreeMap<&str, &str> = NAME_CONST
        .finditer(src)
        .into_iter()
        .map(|m| (m.g(1), m.g(2)))
        .collect();
    let Some(start) = src.find(HISTORY_OPEN) else {
        return Err(
            "DOCUMENT_HISTORY was not found; a pin read from nothing is not a pin.".to_string(),
        );
    };
    let Some(end) = src[start..].find("\n];").map(|i| start + i) else {
        return Err("DOCUMENT_HISTORY has no end; refusing to guess where it stops.".to_string());
    };
    let mut newest: BTreeMap<String, u64> = BTreeMap::new();
    let mut document: Option<&str> = None;
    for line in py::splitlines(&src[start..end]) {
        if let Some(got) = DOCUMENT.match_(line) {
            document = Some(got.g(1));
            continue;
        }
        let (Some(got), Some(doc)) = (REVISION.match_(line), document) else {
            continue;
        };
        let Some(name) = names.get(doc) else {
            return Err(format!(
                "`{doc}` is used in DOCUMENT_HISTORY but names no string."
            ));
        };
        let revision = number(got.g(1))?;
        let entry = newest.entry(name.to_string()).or_insert(0);
        *entry = (*entry).max(revision);
        document = None;
    }
    Ok(newest)
}

/// `document name -> the revision the C consumer is written against`; the `fail` message when a
/// named slot has no revision.
fn consumer_pins(src: &str) -> Result<BTreeMap<String, u64>, String> {
    let mut names: BTreeMap<u64, &str> = BTreeMap::new();
    for m in PIN_NAME.finditer(src) {
        names.insert(number(m.g(1))?, m.g(2));
    }
    let mut revs: BTreeMap<u64, u64> = BTreeMap::new();
    for m in PIN_REVISION.finditer(src) {
        revs.insert(number(m.g(1))?, number(m.g(2))?);
    }
    let mut out = BTreeMap::new();
    for (index, name) in &names {
        let Some(revision) = revs.get(index) else {
            return Err(format!("`revisioned[{index}]` ({name}) names no revision."));
        };
        out.insert(name.to_string(), *revision);
    }
    Ok(out)
}

/// What a file read gives the script: its text, or the line its traceback ends with.
type Read = Result<String, String>;

fn failed(why: &str) -> Report {
    Report::refused(format!("doc-revision-consumer-pin: FAIL -- {why}"))
}

/// The script's `main` over the two files as read; `shown` is how it names the consumer.
fn evaluate(ssot: Read, consumer: impl FnOnce() -> Read, shown: &str) -> Report {
    let ssot = match ssot {
        Ok(text) => text,
        Err(traceback) => return Report::refused(traceback),
    };
    let newest = match newest_revisions(&ssot) {
        Ok(newest) => newest,
        Err(why) => return failed(&why),
    };
    let consumer = match consumer() {
        Ok(text) => text,
        Err(traceback) => return Report::refused(traceback),
    };
    let pinned = match consumer_pins(&consumer) {
        Ok(pinned) => pinned,
        Err(why) => return failed(&why),
    };
    // Either side empty means the parser stopped matching, and a check with no population must
    // not report agreement.
    if newest.is_empty() {
        return failed("DOCUMENT_HISTORY yielded NO document; the parser matched nothing.");
    }
    if pinned.is_empty() {
        return failed("the C consumer yielded NO pinned revision; the parser matched nothing.");
    }
    let mut stale = Vec::new();
    for (name, want) in &pinned {
        let Some(have) = newest.get(name) else {
            return failed(&format!(
                "the C consumer pins `{name}`, which DOCUMENT_HISTORY does not declare."
            ));
        };
        if have != want {
            stale.push((name, want, have));
        }
    }
    let mut report = Report::default();
    if !stale.is_empty() {
        for (name, want, have) in &stale {
            report.err(format!(
                "doc-revision-consumer-pin: FAIL -- `{name}` is pinned at revision {want} in \
                 {shown}, but DOCUMENT_HISTORY emits {have}. The document that moved is in another \
                 crate, so no `cargo test -p wz-capture` can fail on this."
            ));
        }
        report.err(format!(
            "doc-revision-consumer-pin: {} stale pin(s) of {} read. Layer C1bo reports only the \
             FIRST, so fix every line above in one edit.",
            stale.len(),
            pinned.len()
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "doc-revision-consumer-pin: {} consumer pin(s) agree with DOCUMENT_HISTORY's {} \
         document(s)",
        pinned.len(),
        newest.len()
    ));
    report
}

/// One file of the tree as the script reads it.
fn read(corpus: &Corpus, root: &Path, rel: &str) -> Read {
    let path = root.join(rel);
    match corpus.file(rel) {
        None => Err(format!(
            "FileNotFoundError: [Errno 2] No such file or directory: {}",
            py_str(&path.display().to_string())
        )),
        Some(file) => file
            .text()
            .map(py::universal_newlines)
            .map_err(|e| format!("doc-revision-consumer-pin: FAIL -- cannot read {rel}: {e}")),
    }
}

fn check(corpus: &Corpus, root: &Path) -> Report {
    evaluate(
        read(corpus, root, SSOT),
        || read(corpus, root, CONSUMER),
        CONSUMER,
    )
}

/// What the pins of `corpus` disagree with it in, a finding a pin.
fn changed(corpus: &Corpus) -> Result<Vec<Found>, String> {
    let report = check(corpus, Path::new(""));
    let found: Vec<Found> = report
        .stderr
        .lines()
        .filter(|line| line.contains(" is pinned at revision "))
        .map(|line| Found::at_line(line.to_string()))
        .collect();
    if report.code != 0 && found.is_empty() {
        return Err(report.stderr.trim_end().to_string());
    }
    Ok(found)
}

// ── the selftest ────────────────────────────────────────────────────────────

const FIXTURE_SSOT: &str = concat!(
    "pub const CENSUS: &str = \"census\";\n",
    "pub const FIELDS: &str = \"fields\";\n",
    // A name with digits in it, in both the constant and the string: such a document was once
    // skipped on both sides and its pin never compared.
    "pub const E2E_X: &str = \"e2e_x\";\n",
    "pub const DOCUMENT_HISTORY: &[DocumentShape] = &[\n",
    "    DocumentShape {\n        document: CENSUS,\n        revision: 1,\n    },\n",
    "    DocumentShape {\n        document: CENSUS,\n        revision: 3,\n    },\n",
    "    DocumentShape {\n        document: FIELDS,\n        revision: 2,\n    },\n",
    "    DocumentShape {\n        document: E2E_X,\n        revision: 5,\n    },\n",
    "];\n",
    // After the array, and it must not raise the ceiling.
    "const F: Shape = Shape {\n        document: CENSUS,\n        revision: 99,\n    };\n",
);

const FIXTURE_CONSUMER: &str = concat!(
    "    revisioned[0].name = \"census\";\n    revisioned[0].revision = 3;\n",
    "    revisioned[1].name = \"fields\";\n    revisioned[1].revision = 2;\n",
    "    revisioned[3].name = \"e2e_x\";\n    revisioned[3].revision = 5;\n",
);

/// The name a selftest fixture's consumer goes by.
const FIXTURE_SHOWN: &str = "c_abi_consumer.c";

/// One case: its name, the two files and the exit code it must give.
fn cases() -> Vec<(&'static str, String, String, u8)> {
    let (ssot, ok) = (FIXTURE_SSOT.to_string(), FIXTURE_CONSUMER.to_string());
    vec![
        ("the clean fixture agrees", ssot.clone(), ok.clone(), 0),
        (
            "a stale consumer pin is refused",
            ssot.clone(),
            ok.replace("revisioned[0].revision = 3", "revisioned[0].revision = 2"),
            1,
        ),
        (
            "EVERY stale pin is reported, not only the first",
            ssot.clone(),
            ok.replace("= 3", "= 1")
                .replace("[1].revision = 2", "[1].revision = 1"),
            1,
        ),
        (
            "a stale pin on a document whose name has digits is refused",
            ssot.clone(),
            ok.replace("revisioned[3].revision = 5", "revisioned[3].revision = 4"),
            1,
        ),
        (
            "an empty consumer is refused, not passed",
            ssot.clone(),
            String::new(),
            1,
        ),
        (
            "an empty history is refused, not passed",
            "pub const X: &str = \"x\";\n".to_string(),
            ok.clone(),
            1,
        ),
        (
            "a document the history does not declare is refused",
            ssot,
            format!("{ok}    revisioned[2].name = \"ghost\";\n    revisioned[2].revision = 1;\n"),
            1,
        ),
    ]
}

fn run_case(ssot: &str, consumer: &str) -> Report {
    evaluate(
        Ok(ssot.to_string()),
        || Ok(consumer.to_string()),
        FIXTURE_SHOWN,
    )
}

fn selftest() -> Report {
    let mut report = Report::default();
    let all = cases();
    let mut failed = false;
    for (name, ssot, consumer, want) in &all {
        let got = run_case(ssot, consumer);
        report.stdout.push_str(&got.stdout);
        report.stderr.push_str(&got.stderr);
        if got.code != *want {
            report.err(format!(
                "doc-revision-consumer-pin: SELFTEST FAIL -- {name}: wanted rc={want}, got rc={}",
                got.code
            ));
            failed = true;
        }
    }
    if failed {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "doc-revision-consumer-pin: selftest ok -- {} case(s): a clean pair, a stale pin, TWO \
         stale pins reported together, a stale pin on a document whose name has digits, an empty \
         consumer, an empty history, and a document the SSOT does not declare",
        all.len()
    ));
    report
}

/// The gate.
pub struct DocRevisionConsumerPin;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DocRevisionConsumerPin;

impl Gate for DocRevisionConsumerPin {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify doc_revision_consumer_pin")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, cx.root()),
            Err(e) => failed(&format!("the tree cannot be read: {e}")),
        }
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        [SSOT, CONSUMER]
            .iter()
            .any(|path| moved.paths.contains(*path))
            .then(|| changed(tree))
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [] => self.check(cx),
            [one] if one == "--selftest" => selftest(),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(format!(
                    "doc-revision-consumer-pin: FAIL -- unknown argument(s) {}; the only option \
                     is `--selftest`.",
                    py_str_list(argv)
                ));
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
        assert_eq!(super::GATE.name(), "doc_revision_consumer_pin");
    }

    #[test]
    fn doc_revision_answers_a_change_of_either_file() {
        let tree = |consumer: &str| {
            Corpus::in_memory([
                (SSOT, FIXTURE_SSOT.to_string()),
                (CONSUMER, consumer.to_string()),
            ])
        };
        let stale = tree(&FIXTURE_CONSUMER.replace(".revision = 3", ".revision = 2"));
        for path in [SSOT, CONSUMER] {
            let found = GATE.change(&stale, &Moved::of(&[path])).unwrap().unwrap();
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0]
                .text
                .contains("`census` is pinned at revision 2 in"));
            let agreed = GATE.change(&tree(FIXTURE_CONSUMER), &Moved::of(&[path]));
            assert_eq!(agreed, Some(Ok(Vec::new())));
        }
        // Red if a tree the pins cannot be read from answers that they agree.
        assert!(matches!(
            GATE.change(&tree(""), &Moved::of(&[CONSUMER])),
            Some(Err(_))
        ));
        assert_eq!(GATE.change(&stale, &Moved::of(&["docs/a.md"])), None);
    }

    fn holds(index: usize) -> Report {
        let all = cases();
        let (name, ssot, consumer, want) = &all[index];
        let got = run_case(ssot, consumer);
        assert_eq!(got.code, *want, "{name}: {}{}", got.stdout, got.stderr);
        got
    }

    #[test]
    fn the_clean_fixture_agrees() {
        let got = holds(0);
        assert_eq!(
            got.stdout,
            "doc-revision-consumer-pin: 3 consumer pin(s) agree with DOCUMENT_HISTORY's 3 \
             document(s)\n"
        );
    }

    #[test]
    fn a_stale_consumer_pin_is_refused() {
        let got = holds(1);
        assert_eq!(
            got.stderr,
            "doc-revision-consumer-pin: FAIL -- `census` is pinned at revision 2 in \
             c_abi_consumer.c, but DOCUMENT_HISTORY emits 3. The document that moved is in \
             another crate, so no `cargo test -p wz-capture` can fail on this.\n\
             doc-revision-consumer-pin: 1 stale pin(s) of 3 read. Layer C1bo reports only the \
             FIRST, so fix every line above in one edit.\n"
        );
    }

    #[test]
    fn every_stale_pin_is_reported_not_only_the_first() {
        let got = holds(2);
        let lines: Vec<&str> = got.stderr.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("`census` is pinned at revision 1"));
        assert!(lines[1].contains("`fields` is pinned at revision 1"));
        assert!(lines[2].starts_with("doc-revision-consumer-pin: 2 stale pin(s) of 3 read."));
    }

    #[test]
    fn a_stale_pin_on_a_document_whose_name_has_digits_is_refused() {
        assert!(holds(3).stderr.contains("`e2e_x` is pinned at revision 4"));
    }

    #[test]
    fn an_empty_consumer_is_refused_not_passed() {
        assert_eq!(
            holds(4).stderr,
            "doc-revision-consumer-pin: FAIL -- the C consumer yielded NO pinned revision; the \
             parser matched nothing.\n"
        );
    }

    #[test]
    fn an_empty_history_is_refused_not_passed() {
        assert_eq!(
            holds(5).stderr,
            "doc-revision-consumer-pin: FAIL -- DOCUMENT_HISTORY was not found; a pin read from \
             nothing is not a pin.\n"
        );
    }

    #[test]
    fn a_document_the_history_does_not_declare_is_refused() {
        assert_eq!(
            holds(6).stderr,
            "doc-revision-consumer-pin: FAIL -- the C consumer pins `ghost`, which \
             DOCUMENT_HISTORY does not declare.\n"
        );
    }

    #[test]
    fn the_selftest_carries_each_cases_output() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        let out: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(out.len(), 2);
        assert!(out[1].starts_with("doc-revision-consumer-pin: selftest ok -- 7 case(s): "));
        assert_eq!(report.stderr.lines().count(), 2 + 3 + 2 + 1 + 1 + 1);
    }

    #[test]
    fn the_readers_refuse_what_they_cannot_read() {
        let open = FIXTURE_SSOT.replace("\n];\n", "\n");
        assert_eq!(
            newest_revisions(&open),
            Err("DOCUMENT_HISTORY has no end; refusing to guess where it stops.".to_string())
        );
        let unnamed = FIXTURE_SSOT.replace("document: FIELDS", "document: GONE");
        assert_eq!(
            newest_revisions(&unnamed),
            Err("`GONE` is used in DOCUMENT_HISTORY but names no string.".to_string())
        );
        assert_eq!(
            consumer_pins("revisioned[7].name = \"x\";\n"),
            Err("`revisioned[7]` (x) names no revision.".to_string())
        );
        assert_eq!(
            consumer_pins(
                "revisioned[0].name = \"x\";\nrevisioned[0].revision = 99999999999999999999;\n"
            ),
            Err("`99999999999999999999` is not a number this gate can read.".to_string())
        );
    }

    #[test]
    fn the_tree_is_read_from_the_corpus() {
        let root = Path::new("/r");
        let corpus = Corpus::in_memory([(SSOT, FIXTURE_SSOT), (CONSUMER, FIXTURE_CONSUMER)]);
        assert_eq!(check(&corpus, root).code, 0);
        let stale = FIXTURE_CONSUMER.replace("revision = 5", "revision = 1");
        let corpus = Corpus::in_memory([(SSOT, FIXTURE_SSOT), (CONSUMER, stale.as_str())]);
        assert!(check(&corpus, root)
            .stderr
            .contains(&format!("in {CONSUMER}, but DOCUMENT_HISTORY emits 5.")));
        let corpus = Corpus::in_memory([(SSOT, FIXTURE_SSOT)]);
        assert_eq!(
            check(&corpus, root).stderr,
            "FileNotFoundError: [Errno 2] No such file or directory: \
             '/r/crates/wz-capi-dissect/tests/c_abi_consumer.c'\n"
        );
        // The history is read first: its failure is reported before the consumer is looked for.
        let corpus = Corpus::in_memory([(SSOT, "")]);
        assert!(check(&corpus, root)
            .stderr
            .starts_with("doc-revision-consumer-pin: FAIL -- DOCUMENT_HISTORY was not found"));
    }

    #[test]
    fn only_a_lone_selftest_is_an_option() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let gate = DocRevisionConsumerPin;
        assert_eq!(gate.main(&cx, &["--selftest".to_string()]).code, 0);
        let two = gate.main(&cx, &["--selftest".to_string(), "x".to_string()]);
        assert_eq!(two.code, 2);
        assert_eq!(
            two.stderr,
            "doc-revision-consumer-pin: FAIL -- unknown argument(s) ['--selftest', 'x']; the only \
             option is `--selftest`.\n"
        );
        let check = gate.main(&cx, &[]);
        assert_eq!(check.code, 1);
        assert!(check
            .stderr
            .starts_with("doc-revision-consumer-pin: FAIL -- the tree cannot be read: "));
    }
}
