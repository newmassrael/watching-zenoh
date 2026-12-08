// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `replication_log_funnel_gate`: every `&mut self` method of the storage state that changes a
//! digest source also names the replication log field.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! replication_log_funnel_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The storage's replication digest is read off a maintained log, which goes stale when a write
//! path does not tell it, and the compiler cannot say so. The digest sources are the fields
//! `replication_event_stream` reads, with the helpers it calls in the same file expanded; the
//! population is every `&mut self` method of the storage state whose body names one of them; and
//! each must also name the replication log field. Nothing is listed: a new field or write path
//! joins by what the code does. A population of zero is a failure. That the log is updated
//! correctly is the differential tests' and the debug assertion's to judge; this holds that a new
//! write path was considered at all.
//!
//! # Differences from the script
//!
//! 1. A selftest assertion that fails is one line on stderr naming it, exit 1; the script ends
//!    with an `AssertionError` traceback, exit 1.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates/wz-storage/src/storage_state.rs"],
    env: &[],
    outside: &[],
};

const TARGET: &str = "crates/wz-storage/src/storage_state.rs";
/// The function whose body defines what the digest is a function of.
const SOURCE_DEFINER: &str = "replication_event_stream";
/// The function required to consult the log, which the log field is read out of.
const LOG_READER: &str = "replication_digest";

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")])
    .description("R2354 (no register item) — a write path that changes a digest source must");

/// `self.<name>`, a field or a method; rustfmt breaks a long chain right after the receiver,
/// so the dot may have whitespace on either side.
static SELF_MEMBER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bself\s*\.\s*([A-Za-z_][A-Za-z0-9_]*)", pyre::NONE));
/// A top-level item inside an `impl` block, at rustfmt's four-space indent.
static FN_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^    (?:pub(?:\([^)]*\))? )?(?:async )?fn ([A-Za-z_][A-Za-z0-9_]*)",
        pyre::NONE,
    )
});

/// The file without its `#[cfg(test)]` block, which is its last item at column 0.
fn strip_tests(source: &str) -> &str {
    match source.find("\n#[cfg(test)]\n") {
        Some(idx) => &source[..idx],
        None => source,
    }
}

/// One `impl`-level function: its name, whether it takes `&mut self`, and its body.
#[derive(Clone, Debug)]
struct Function {
    name: String,
    takes_mut: bool,
    body: String,
}

/// Every `impl`-level function, its body running from the signature to the closing `    }`.
fn functions(source: &str) -> Vec<Function> {
    let lines = py::splitlines(source);
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(m) = FN_OPEN.match_(lines[i]) else {
            i += 1;
            continue;
        };
        let start = i;
        let mut end = i + 1;
        while end < lines.len() && lines[end] != "    }" {
            end += 1;
        }
        let body = lines[start..end].join("\n");
        let mut sig_end = start;
        while sig_end < end && !py::rstrip(lines[sig_end]).ends_with('{') {
            sig_end += 1;
        }
        let last = (sig_end + 1).min(lines.len());
        let signature = lines[start..last].join("\n");
        out.push(Function {
            name: m.g(1).to_string(),
            takes_mut: signature.contains("&mut self"),
            body,
        });
        i = end + 1;
    }
    out
}

/// The `self.<name>` members a body names, as exact names.
fn members(body: &str) -> BTreeSet<String> {
    SELF_MEMBER
        .finditer(body)
        .into_iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

/// The fields the digest is a function of, expanded from the definer through the helpers of
/// this file it calls; or the failure that there is no definer.
fn digest_sources(fns: &[Function]) -> (BTreeSet<String>, Vec<String>) {
    let mut by_name: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for f in fns {
        by_name.insert(&f.name, &f.body);
    }
    if !by_name.contains_key(SOURCE_DEFINER) {
        return (
            BTreeSet::new(),
            vec![format!(
                "`{SOURCE_DEFINER}` is not defined in {TARGET} \u{2014} the digest's source set \
                 cannot be derived, so this gate has no population and must not report a pass"
            )],
        );
    }
    let mut fields = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![SOURCE_DEFINER.to_string()];
    while let Some(f) = pending.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        for member in members(by_name[f.as_str()]) {
            if by_name.contains_key(member.as_str()) {
                pending.push(member);
            } else {
                fields.insert(member);
            }
        }
    }
    (fields, Vec::new())
}

/// What a scan derives.
#[derive(Debug, Default)]
struct Scan {
    fields: Vec<String>,
    log_field: Option<String>,
    population: Vec<String>,
    offenders: Vec<String>,
}

fn scan(source: &str) -> (Scan, Vec<String>) {
    let fns = functions(strip_tests(source));
    let (fields, mut failures) = digest_sources(&fns);
    let defined: BTreeSet<&str> = fns.iter().map(|f| f.name.as_str()).collect();
    let mut log_field = None;
    for f in fns.iter().filter(|f| f.name == LOG_READER) {
        // The log is the one member the reader names that is neither a digest source nor a
        // method: two would leave the gate guessing which the invariant is about.
        let candidates: Vec<String> = members(&f.body)
            .into_iter()
            .filter(|m| !fields.contains(m) && !defined.contains(m.as_str()))
            .collect();
        if candidates.len() == 1 {
            log_field = Some(candidates[0].clone());
        } else {
            let shown = if candidates.is_empty() {
                "none".to_string()
            } else {
                candidates.join(", ")
            };
            failures.push(format!(
                "`{LOG_READER}` names {} field(s) that are neither a digest source nor a method \
                 ({shown}) \u{2014} the log field cannot be derived, so this gate has no subject",
                candidates.len()
            ));
        }
    }
    if log_field.is_none() && failures.is_empty() {
        failures.push(format!(
            "`{LOG_READER}` is not defined in {TARGET} \u{2014} the invariant this gate checks \
             has no subject"
        ));
    }
    let population: Vec<&Function> = fns
        .iter()
        .filter(|f| f.takes_mut && members(&f.body).iter().any(|m| fields.contains(m)))
        .collect();
    if !fields.is_empty() && population.is_empty() {
        failures.push(format!(
            "no `&mut self` method in {TARGET} names any digest source ({}) \u{2014} either the \
             storage stopped having write paths or this gate stopped finding them",
            fields.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    let offenders: Vec<String> = match &log_field {
        Some(log) => population
            .iter()
            .filter(|f| !members(&f.body).contains(log))
            .map(|f| f.name.clone())
            .collect(),
        None => Vec::new(),
    };
    for name in &offenders {
        failures.push(format!(
            "`{name}` changes a digest source but never names `self.{}` \u{2014} a \
             maintained digest cannot hear about a write path that does not tell it",
            log_field.as_deref().unwrap_or("None")
        ));
    }
    (
        Scan {
            fields: fields.into_iter().collect(),
            log_field,
            population: population.iter().map(|f| f.name.clone()).collect(),
            offenders,
        },
        failures,
    )
}

/// The selftest's tree: a helper reached through a rustfmt-broken receiver, and a member whose
/// name has a digest source as a prefix.
const GOOD: &str = r#"
impl<B: StorageBackend> StorageState<B> {
    fn replication_event_stream(&self) -> impl Iterator<Item = ()> {
        self.latest.iter().chain(
            self
                .wildcard_entries()
                .map(|e| e),
        )
    }

    fn wildcard_entries(&self) -> impl Iterator<Item = ()> {
        self.wildcard_puts
            .iter()
            .chain(self.wildcard_deletes.iter())
    }

    fn latest_mode(&self) -> bool {
        true
    }

    pub fn replication_digest(&mut self, hot: u64) -> Digest {
        debug_assert!(self.latest_mode());
        self.replication_log.digest_from(hot)
    }

    fn record_latest(&mut self, key: &str) {
        if self.latest_mode() {
            self.replication_log.apply(key);
        }
        self.latest.insert(key);
    }

    fn sweep(&mut self) {
        self.replication_log.apply("x");
        self.wildcard_puts.clear();
        self.wildcard_deletes.clear();
    }

    pub fn peek(&self) -> usize {
        self.latest.len()
    }
}

#[cfg(test)]
mod tests {
    fn t() {
        let mut s = state();
        s.latest.insert("free");
    }
}
"#;

/// The selftest's assertions that do not hold, by what each says.
fn selftest_failures() -> Vec<String> {
    let mut bad = Vec::new();
    let mut expect = |holds: bool, what: &str, seen: String| {
        if !holds {
            bad.push(format!("{what}: {seen}"));
        }
    };
    let (ok, failures) = scan(GOOD);
    expect(
        failures.is_empty(),
        "the good tree fails",
        format!("{failures:?}"),
    );
    expect(
        ok.fields == ["latest", "wildcard_deletes", "wildcard_puts"],
        "the digest sources are not the three",
        format!("{ok:?}"),
    );
    expect(
        ok.log_field.as_deref() == Some("replication_log"),
        "the log field is not replication_log",
        format!("{ok:?}"),
    );
    expect(
        ok.population == ["record_latest", "sweep"],
        "the write paths are not record_latest and sweep",
        format!("{ok:?}"),
    );
    let silent = GOOD.replace("        self.replication_log.apply(\"x\");\n", "");
    let (_, failures) = scan(&silent);
    expect(
        failures.iter().any(|f| f.contains("`sweep`")),
        "a write path that forgets the log is not named",
        format!("{failures:?}"),
    );
    // `peek` reads a digest source and never names the log: the good tree passes only
    // because it takes `&self`, so the same method taking `&mut self` is an offender.
    let writer = GOOD.replace("pub fn peek(&self)", "pub fn peek(&mut self)");
    let (_, failures) = scan(&writer);
    expect(
        failures.iter().any(|f| f.contains("`peek`")),
        "a read-only method passes for a reason other than its receiver",
        format!("{failures:?}"),
    );
    let renamed = GOOD.replace("fn replication_event_stream", "fn something_else");
    let (result, failures) = scan(&renamed);
    expect(
        failures
            .iter()
            .any(|f| f.contains("source set cannot be derived")),
        "a missing source definer is not a failure",
        format!("{failures:?}"),
    );
    expect(
        result.fields.is_empty(),
        "a missing source definer derives sources",
        format!("{result:?}"),
    );
    let no_writers = GOOD
        .replace("fn record_latest(&mut self", "fn record_latest(&self")
        .replace("fn sweep(&mut self", "fn sweep(&self");
    let (_, failures) = scan(&no_writers);
    expect(
        failures.iter().any(|f| f.contains("stopped finding them")),
        "a storage with no write path is not a failure",
        format!("{failures:?}"),
    );
    bad
}

fn check_text(text: &str) -> Report {
    let mut report = Report::default();
    let (result, failures) = scan(text);
    let clean = result.population.len() - result.offenders.len();
    let or_none = |items: &[String]| {
        if items.is_empty() {
            "none".to_string()
        } else {
            items.join(", ")
        }
    };
    report.out(format!(
        "  replication-log-funnel: {} digest source(s) ({}) -> {} write path(s) ({}), {clean} \
         naming `self.{}`",
        result.fields.len(),
        or_none(&result.fields),
        result.population.len(),
        or_none(&result.population),
        result.log_field.as_deref().unwrap_or("None")
    ));
    if !failures.is_empty() {
        report.err("replication-log-funnel FAIL:");
        for line in failures {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
    }
    report
}

/// The gate.
pub struct ReplicationLogFunnelGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ReplicationLogFunnelGate;

impl Gate for ReplicationLogFunnelGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify replication_log_funnel_gate")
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
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("replication-log-funnel FAIL: {e}")),
        };
        match corpus.text(TARGET) {
            Ok(Some(text)) => check_text(&py::universal_newlines(text)),
            Ok(None) => {
                Report::refused(format!("replication-log-funnel FAIL: {TARGET} is missing"))
            }
            Err(e) => Report::refused(format!("replication-log-funnel FAIL: {TARGET}: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let bad = selftest_failures();
        let mut report = Report::default();
        if bad.is_empty() {
            report.out("replication-log-funnel-gate: selftest OK");
            return report;
        }
        for b in bad {
            report.err(format!("replication-log-funnel-gate: selftest FAIL: {b}"));
        }
        report.code = 1;
        report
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "replication_log_funnel_gate");
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn replication_log_funnel_gate_selftest_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn replication_log_funnel_gate_derives_sources_log_and_write_paths() {
        let (ok, failures) = scan(GOOD);
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(ok.fields, ["latest", "wildcard_deletes", "wildcard_puts"]);
        assert_eq!(ok.log_field.as_deref(), Some("replication_log"));
        assert_eq!(ok.population, ["record_latest", "sweep"]);
        assert_eq!(
            check_text(GOOD).stdout,
            "  replication-log-funnel: 3 digest source(s) (latest, wildcard_deletes, \
             wildcard_puts) -> 2 write path(s) (record_latest, sweep), 2 naming \
             `self.replication_log`\n"
        );
    }

    #[test]
    fn replication_log_funnel_gate_names_a_write_path_that_forgets_the_log() {
        let silent = GOOD.replace("        self.replication_log.apply(\"x\");\n", "");
        let report = check_text(&silent);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "replication-log-funnel FAIL:\n  - `sweep` changes a digest source but never names \
             `self.replication_log` \u{2014} a maintained digest cannot hear about a write path \
             that does not tell it\n"
        );
    }

    #[test]
    fn replication_log_funnel_gate_refuses_a_missing_definer_or_no_writer() {
        let renamed = GOOD.replace("fn replication_event_stream", "fn something_else");
        let (result, failures) = scan(&renamed);
        assert!(result.fields.is_empty());
        assert!(failures[0].contains("source set cannot be derived"));
        let no_writers = GOOD
            .replace("fn record_latest(&mut self", "fn record_latest(&self")
            .replace("fn sweep(&mut self", "fn sweep(&self");
        let (_, failures) = scan(&no_writers);
        assert!(failures.iter().any(|f| f.contains("stopped finding them")));
    }

    #[test]
    fn replication_log_funnel_gate_needs_exactly_one_log_candidate() {
        let two = GOOD.replace(
            "        self.replication_log.digest_from(hot)\n",
            "        self.replication_log.digest_from(self.other)\n",
        );
        let (result, failures) = scan(&two);
        assert_eq!(result.log_field, None);
        assert!(failures[0].contains(
            "names 2 field(s) that are neither a digest source nor a method (other, replication_log)"
        ));
        let gone = GOOD.replace("pub fn replication_digest", "pub fn digest_elsewhere");
        let (_, failures) = scan(&gone);
        assert!(failures.iter().any(|f| f.contains("is not defined in")));
    }

    #[test]
    fn replication_log_funnel_gate_mirrors_its_argparse() {
        let p = "wz-verify replication_log_funnel_gate";
        let parse = |args: &[&str]| CLI.parse(p, &argv(args));
        assert!(!parse(&[]).unwrap().flag("selftest"));
        assert!(parse(&["--self"]).unwrap().flag("selftest"));
        let unknown = parse(&["--check"]).unwrap_err();
        assert_eq!(unknown.code, 2);
        assert_eq!(
            unknown.stderr,
            "usage: wz-verify replication_log_funnel_gate [-h] [--selftest]\n\
             wz-verify replication_log_funnel_gate: error: unrecognized arguments: --check\n"
        );
        let help = parse(&["-h"]).unwrap_err();
        assert_eq!(help.code, 0);
        assert!(help.stdout.ends_with("  --selftest\n"));
    }
}
