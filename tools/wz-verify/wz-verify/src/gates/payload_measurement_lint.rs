// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `payload-measurement lint`: a payload total of `wz-capture` is written only by the door that
//! can say "unknown".
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! payload_measurement_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. It takes no argument and has
//! no selftest; the tests here drive each outcome over built trees.
//!
//! # The rule
//!
//! A payload total may only be written by the door that can say "unknown":
//! `KeyexprCounts::record_payload`, whose parameter is an `Option`. A plain assignment to the byte
//! total outside that door is a finding, because an assignment cannot express a payload this build
//! cannot size, and a carrier written that way reports a confident wrong figure.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's `.rs` files under `crates/wz-capture` (tracked, and untracked
//!    ones git does not ignore), where the script walks the directory and so also reads a file
//!    git ignores; both skip a `target` directory.
//! 2. The script ignores its arguments; so does the port, and `--selftest` runs the lint.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const CRATE: &str = "crates/wz-capture";
const DOOR: &str = "record_payload";
const GUARDED_TYPE: &str = "KeyexprCounts";
/// Below this the scan read the wrong tree.
const MIN_FILES: usize = 8;

static FN_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?fn\s+{DOOR}\s*\("),
        pyre::NONE,
    )
});
static SELF_WRITE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"self\.(\w+)\s*(?:\+|-|\*|/)?=[^=]", pyre::NONE));
static LITERAL_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"\b{GUARDED_TYPE}\s*\{{"), pyre::NONE));

/// The gate.
pub struct PayloadMeasurementLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PayloadMeasurementLint;

/// Comment and string-literal content replaced by spaces, character for character, newlines
/// kept.
fn blank_noncode(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, seg: &[char]| {
        for &c in seg {
            out.push(if c == '\n' { '\n' } else { ' ' });
        }
    };
    let find = |from: usize, what: &[char]| -> Option<usize> {
        (from..n).find(|&k| chars[k..].starts_with(what))
    };
    let mut i = 0;
    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let j = find(i, &['\n']).unwrap_or(n);
            blank(&mut out, &chars[i..j]);
            i = j;
        } else if c == '/' && next == Some('*') {
            let j = find(i + 2, &['*', '/']).map_or(n, |j| j + 2);
            blank(&mut out, &chars[i..j]);
            i = j;
        } else if c == 'r' && matches!(next, Some('#') | Some('"')) {
            let mut k = i + 1;
            while k < n && chars[k] == '#' {
                k += 1;
            }
            if k < n && chars[k] == '"' {
                let mut close = vec!['"'];
                close.extend(std::iter::repeat_n('#', k - i - 1));
                let j = find(k + 1, &close).map_or(n, |j| j + close.len());
                blank(&mut out, &chars[i..j]);
                i = j;
            } else {
                out.push(c);
                i += 1;
            }
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                if chars[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            let j = j.min(n);
            blank(&mut out, &chars[i..j]);
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// `[start, end)` of the brace-delimited body opening at or after `start`.
fn body_span(lines: &[String], start: usize) -> (usize, usize) {
    let mut depth = 0i64;
    let mut opened = false;
    for (k, line) in lines.iter().enumerate().skip(start) {
        depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
        opened = opened || line.contains('{');
        if opened && depth <= 0 {
            return (start, k + 1);
        }
    }
    (start, lines.len())
}

/// The door's file, its body's lines and the fields it writes (sorted).
fn find_door(files: &[(String, Vec<String>)]) -> Option<(usize, usize, usize, Vec<String>)> {
    for (f, (_, lines)) in files.iter().enumerate() {
        for (i, line) in lines.iter().enumerate() {
            if FN_OPEN.match_(line).is_some() {
                let (lo, hi) = body_span(lines, i);
                let mut fields: Vec<String> = lines[lo..hi]
                    .iter()
                    .flat_map(|row| SELF_WRITE.findall(row))
                    .collect();
                fields.sort();
                fields.dedup();
                return Some((f, lo, hi, fields));
            }
        }
    }
    None
}

/// The crate's files, sorted by path parts as the script's `sorted(rglob)` is, read as it
/// reads them.
fn crate_files(corpus: &Corpus) -> Vec<(String, String)> {
    let prefix = format!("{CRATE}/");
    let mut files: Vec<(String, String)> = Vec::new();
    for (path, entry) in corpus.entries_in(&[format!("{prefix}**/*.rs")]) {
        let Some(rel) = path.strip_prefix(&prefix) else {
            continue;
        };
        if !entry.is_blob() || !path.ends_with(".rs") || rel.split('/').any(|p| p == "target") {
            continue;
        }
        let bytes = corpus.read(path).ok().flatten().unwrap_or(&[]);
        files.push((
            path.clone(),
            py::universal_newlines(&py::decode_replace(bytes)),
        ));
    }
    files.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    files
}

fn lint(files: Vec<(String, String)>) -> Report {
    let files: Vec<(String, Vec<String>)> = files
        .into_iter()
        .map(|(path, text)| {
            let lines = py::splitlines(&blank_noncode(&text))
                .into_iter()
                .map(str::to_string)
                .collect();
            (path, lines)
        })
        .collect();
    if files.len() < MIN_FILES {
        return Report::refused(format!(
            "payload-measurement lint: FAIL \u{2014} scanned {} file(s) under {CRATE}, fewer \
             than the {MIN_FILES} that tree has. A checker that found nothing to read must not \
             report OK.",
            files.len()
        ));
    }
    let door = find_door(&files).filter(|(_, _, _, fields)| !fields.is_empty());
    let Some((door_file, door_lo, door_hi, guarded)) = door else {
        return Report::refused(format!(
            "payload-measurement lint: FAIL \u{2014} no `fn {DOOR}` writing any `self.<field>` \
             was found under {CRATE}. Either the door was renamed or removed, in which case \
             this gate is blind and the invariant it carries needs a new home, or the scan is \
             wrong. Either way it must not report OK."
        ));
    };
    let alternation = guarded.join("|");
    let assign = Re::new(
        &format!(r"(?<![\w.])((?:\w+\.)+({alternation}))\s*(\+?=)(?!=)(.*)$"),
        pyre::NONE,
    );
    let literal_field = Re::new(&format!(r"^\s*({alternation})\s*:"), pyre::NONE);
    let reads: Vec<Re> = guarded
        .iter()
        .map(|f| Re::new(&format!(r"\.\s*{f}\b"), pyre::NONE))
        .collect();
    let mut findings = Vec::new();
    let mut writes = 0;
    let mut folds = 0;
    for (f, (path, lines)) in files.iter().enumerate() {
        let mut in_literal = 0;
        for (i, line) in lines.iter().enumerate() {
            if f == door_file && (door_lo..door_hi).contains(&i) {
                continue;
            }
            if LITERAL_OPEN.is_match(line) {
                in_literal = 3;
            } else if in_literal > 0 {
                in_literal -= 1;
                if let Some(m) = literal_field.match_(line) {
                    findings.push(format!(
                        "{path}:{}: `{GUARDED_TYPE}` literal sets `{}` directly",
                        i + 1,
                        m.g(1)
                    ));
                }
            }
            let Some(m) = assign.search(line) else {
                continue;
            };
            writes += 1;
            let rhs = m.g(4);
            if reads.iter().any(|read| read.is_match(rhs)) {
                folds += 1;
                continue;
            }
            findings.push(format!(
                "{path}:{}: `{} {}{}`",
                i + 1,
                m.g(1),
                m.g(3),
                py::rstrip(rhs)
            ));
        }
    }
    if writes == 0 {
        return Report::refused(format!(
            "payload-measurement lint: FAIL \u{2014} no write to any of {} was found outside \
             `{DOOR}`. The fold in `KeyexprCounts::add` is one, so a scan seeing none read the \
             wrong tree or its pattern no longer matches this crate's source.",
            py_str_list(&guarded)
        ));
    }
    if !findings.is_empty() {
        let mut report = Report::refused("payload-measurement lint: FAIL");
        for f in &findings {
            report.err(format!("  {f}"));
        }
        report.err(format!(
            "\nA payload total must enter through `KeyexprCounts::{DOOR}`, whose parameter \
             is\nan `Option`: a carrier whose payload is not the field it looks like can then \
             SAY\nso. R311y637 (a query's value rides an ext) and R311y639 (an SHM \
             descriptor\nstands in for data that never crossed the wire) were both bare \
             assignments of\nthis exact shape, and both reported a confident number for a \
             quantity no length\non the wire holds."
        ));
        return report;
    }
    let mut report = Report::default();
    report.out(format!(
        "payload-measurement lint: OK ({} file(s) under {CRATE}; door `{DOOR}` guards {}; \
         {writes} write(s) outside it, all {folds} of them folds)",
        files.len(),
        py_str_list(&guarded)
    ));
    report
}

fn run(cx: &Context) -> Report {
    match cx.corpus() {
        Ok(corpus) => lint(crate_files(corpus)),
        Err(e) => Report::refused(format!("payload-measurement lint: {e}")),
    }
}

impl Gate for PayloadMeasurementLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify payload_measurement_lint")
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
        run(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        run(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{blank_noncode, crate_files, lint};
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "payload_measurement_lint");
    }

    const DOOR: &str = "impl KeyexprCounts {\n    pub fn record_payload(&mut self, n: Option<u64>) {\n        match n {\n            Some(n) => self.payload_bytes += n,\n            None => self.payload_unknown += 1,\n        }\n    }\n    fn add(&mut self, o: &Self) {\n        self.payload_bytes += o.payload_bytes;\n    }\n}\n";

    fn tree(extra: &str) -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = (0..7)
            .map(|k| (format!("crates/wz-capture/src/f{k}.rs"), String::new()))
            .collect();
        files.insert(
            0,
            ("crates/wz-capture/src/agg.rs".to_string(), DOOR.to_string()),
        );
        files.push(("crates/wz-capture/src/z.rs".to_string(), extra.to_string()));
        files
    }

    #[test]
    fn payload_measurement_lint_passes_folds_only() {
        let report = lint(tree("// counts.payload_bytes = x.len() as u64;\n"));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "payload-measurement lint: OK (9 file(s) under crates/wz-capture; door \
             `record_payload` guards ['payload_bytes', 'payload_unknown']; 1 write(s) outside \
             it, all 1 of them folds)\n"
        );
    }

    #[test]
    fn payload_measurement_lint_refuses_a_bare_write_and_a_literal() {
        let report = lint(tree(
            "fn f() {\n    counts.payload_bytes = body.len() as u64;  \n    let k = KeyexprCounts {\n        payload_unknown: 0,\n    };\n}\n",
        ));
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "payload-measurement lint: FAIL\n  crates/wz-capture/src/z.rs:2: \
             `counts.payload_bytes = body.len() as u64;`\n  crates/wz-capture/src/z.rs:4: \
             `KeyexprCounts` literal sets `payload_unknown` directly\n\nA payload total"
        ));
    }

    #[test]
    fn payload_measurement_lint_refuses_a_lost_subject() {
        let few = lint(vec![(
            "crates/wz-capture/src/a.rs".to_string(),
            DOOR.to_string(),
        )]);
        assert!(few
            .stderr
            .contains("scanned 1 file(s) under crates/wz-capture"));
        let mut no_door = tree("");
        no_door[0].1 = String::new();
        assert!(lint(no_door)
            .stderr
            .contains("no `fn record_payload` writing"));
        let mut no_fold = tree("");
        no_fold[0].1 = DOOR.replace("        self.payload_bytes += o.payload_bytes;\n", "");
        assert!(lint(no_fold)
            .stderr
            .contains("no write to any of ['payload_bytes', 'payload_unknown'] was found outside"));
    }

    #[test]
    fn payload_measurement_lint_blanks_comments_and_strings_only() {
        assert_eq!(
            blank_noncode("a \"x\\\"y\" r#\"q\"# /* c */ b // é\n"),
            "a        ".to_string() + "        " + "       b     \n"
        );
        let corpus = Corpus::in_memory([
            ("crates/wz-capture/src/b.rs", "x"),
            ("crates/wz-capture/target/x.rs", "x"),
            ("crates/wz-capture-ext/src/a.rs", "x"),
            ("crates/wz-capture/src/a/b.rs", "x"),
        ]);
        let paths: Vec<String> = crate_files(&corpus).into_iter().map(|f| f.0).collect();
        assert_eq!(
            paths,
            ["crates/wz-capture/src/a/b.rs", "crates/wz-capture/src/b.rs"]
        );
    }
}
