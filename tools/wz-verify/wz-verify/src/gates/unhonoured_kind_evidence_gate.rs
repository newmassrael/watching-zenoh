// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `unhonoured-kind-evidence`: each unhonoured upstream config key that wz's source names
//! carries a verdict of why that naming is not proof wz honours it, and each verdict's anchor
//! holds; each group of keys wz cannot act on names a thing absent from wz's code.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! unhonoured_kind_evidence_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. `scripts/run-ci.sh` and
//! the hook run it with no argument.
//!
//! # The rule
//!
//! Every unhonoured upstream config key says which kind of unhonoured it is, and the kind is
//! checked against the tree. The key lists, the ledger and the kind vocabulary are read from the
//! Rust source with comments stripped; each row's declared kind has its own machine-checked anchor,
//! and a kind this cannot dispatch is a failure. A file whose code names an `UNHONOURED_*` constant
//! enumerates the keys rather than citing them, and is excluded from the citing sites. Every anchor
//! that does not match is a failure, and so is an empty population at every step but the reader-gap
//! list, whose emptiness is the state it exists to reach.
//!
//! # Differences from the script
//!
//! 1. The population is what the corpus lists (README, case 12): every `.rs` path git tracks
//!    plus the untracked ones it does not ignore; Python reads `git ls-files '*.rs'`, tracked
//!    only. The manifests are the corpus's `conformance/**Cargo.toml` likewise.
//! 2. A comment is blanked in place by the language's lexer (`wz_corpus::strip`, README cases
//!    1 to 4) where Python's `rust_comments.strip_comments` scans.
//! 3. A key with a `/` is looked for as itself, then with `.`, and a site is dropped only when
//!    it repeats the one recorded before it, as in Python. Python iterates a `set` of the two
//!    spellings, whose order changes from process to process, so a line both name, before a
//!    later line the slash form names, is counted twice here and once or twice by Python.
//! 4. A file that is not UTF-8 is refused with the decoder error worded as CPython's, which the
//!    port rebuilds from Rust's; the two can name a different byte for a sequence cut short in
//!    the middle of the file.
//! 5. When the reader's source is not there, Python dies with a traceback (exit 1); the port
//!    prints `FileNotFoundError: [Errno 2] No such file or directory: '<path>'` and exits 1.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, strip, Literals};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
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

const SOURCE: &str = crate::pylib::config_reader_source::ZENOH_CONFIG_RS;
const WHOLE: &str = "UNHONOURED_UPSTREAM_CONFIG_KEYS";
const BEYOND: &str = "UNHONOURED_BEYOND_WZ";
const READER_GAP: &str = "UNHONOURED_READER_GAP";
const DISCLAIMER: &str = "NOT-THIS-KEY:";
const SEPARATORS: [char; 2] = ['/', '.'];

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--verbose"], "verbose"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description("R2150 (no register item) — a key's KIND of unhonoured can be wrong, and the\nfour checks guarding the split cannot ask whether it is right.\n\nThe citation reads `no register item` for the reason `wz-verify config_key_fixture_gate`\ngives for its own: the item this closes — unregistered open-debt item 539 — lives\nin the agent-memory register, which has no store id for `gate_provenance_lint.py`\nto resolve. The item is named in prose throughout this header.\n\n## The defect\n\nR2148 split `UNHONOURED_UPSTREAM_CONFIG_KEYS` into two lists: the keys wz\ngenuinely cannot act on (`UNHONOURED_BEYOND_WZ`) and the keys wz ALREADY ACTS ON\nwhose spelling its reader was never taught (`UNHONOURED_READER_GAP`). The\ndifference is the whole of \"what is not supported\" — the first is a feature\nnobody built, which fails visibly; the second is a file an operator already has\nthat looks like it works and does nothing.\n\n`every_unhonoured_key_says_which_kind_of_unhonoured_it_is` makes that split\nTOTAL, DISJOINT, un-orphaned, and forces the two sizes to sum. Not one of those\nfour asks whether a row is in the RIGHT list. So a `BEYOND` row that becomes a\nreader gap — because wz grows the capability — reds nothing, ever.\n\nMeasured on the first run of this gate, with the two lists exactly as R2148 left\nthem: THREE of the seventy-five `BEYOND` rows were already reader gaps.\n\n  * `connect/timeout_ms` — implemented by `StaticConnectRetry::timeout_ms`,\n    which spells the key in its own doc and carries upstream's `-1` / `0` /\n    positive reading, while sitting under a group sentence saying wz's\n    session-open path implements no `connect/*` behaviour at all — next to\n    `connect/retry`, which wz HONOURS.\n  * `downsampling` and `low_pass_filter` — both are rules on wz's composable\n    `InterceptorChain`, under a group sentence saying wz would need \"an\n    interceptor chain configured from the same file\".\n\n## The rule item 539 pre-refuted\n\n\"wz's source names the key, therefore wz honours it\" is FALSE, and the item\nmeasured three counter-reasons before it was filed. This sweep found five in\ntotal, which is why the answer is not one predicate but a DECLARED KIND per row,\neach with its own machine-checked anchor. The kinds and their anchors live in\n`UNHONOURED_CITATION_KINDS` / `UNHONOURED_CITATION_LEDGER`; this file evaluates\nthem.\n\n## What it derives rather than declares\n\nNothing here carries a copy of anything.\n\n  * the three key lists and the ledger come from the Rust source, comments\n    stripped (`deepenable_audit.rust_const`, the reader repaired after a regex\n    counted quoted phrases inside an array's own rationales as entries);\n  * the KIND VOCABULARY comes from `UNHONOURED_CITATION_KINDS`, so a kind this\n    file cannot dispatch is a hard failure rather than a silently skipped row;\n  * the ENUMERATOR EXCLUSION is derived from the source too. A file that\n    enumerates the surface — the definition site, and the drop-in test that\n    imports the list — spells every key, which would make every key \"cited\" and\n    the whole population meaningless (R2148 hit exactly this and had to strike\n    the enumerator by hand). The rule is: a file whose CODE names any\n    `UNHONOURED_*` constant gets its keys FROM the list, so its occurrences are\n    enumeration, not citation. Comments are stripped before that test on\n    purpose — a doc comment that mentions the list by name is still a citing\n    site, and two of this round's own additions are exactly that shape.\n\nEvery anchor is a HARD FAIL when it does not match, and so is an empty\npopulation at any step but one. A gate that cannot find its subject must not\nreport on it. The one is the reader-gap list, whose emptiness is the state it\nexists to reach: a key leaves it only by its reader being built, and with it\nempty every unhonoured key is a beyond-wz claim the group half still grades.\n\n## What this cannot do, stated rather than hidden\n\nThe population is the keys wz NAMES, not the capabilities wz HAS. A capability\ngrown under a spelling of wz's own produces no citation and no row —\n`low_pass_filter` was such a case until this round, and it was found by reading\na group sentence, not by this sweep. That residue is open-debt item 540. What\nthe ledger buys is that a wrong kind now costs a symbol that must exist in wz's\ncode and a list the row must sit in, instead of a sentence.\n\nUsage:\n    bash scripts/wz-verify.sh unhonoured_kind_evidence_gate [--verbose]\n    bash scripts/wz-verify.sh unhonoured_kind_evidence_gate --selftest\n");

static STR_LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));
static LEDGER_ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\(\s*"([^"]*)"\s*,\s*"([^"]*)"\s*,\s*"([^"]*)"\s*,?\s*\)"#,
        pyre::S,
    )
});
static GROUP_ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\(\s*"([^"]*)"\s*,\s*"([^"]*)"\s*,\s*&\[(.*?)\]\s*,?\s*\)"#,
        pyre::S,
    )
});
static BEYOND_DOC: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"((?:^///.*\n)+)pub const UNHONOURED_BEYOND_WZ:", pyre::M));
static CONST_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:pub )?const (UNHONOURED_[A-Z0-9_]+)\s*:", pyre::NONE));
static DERIVED_FROM_UPSTREAM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Derived from zenoh[\w-]* \d", pyre::NONE));
static UPSTREAM_PACKAGE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"package\s*=\s*"zenoh[\w-]*""#, pyre::NONE));

/// One Rust file the sweep reads: its path, its text and its text with comments blanked.
pub struct Src<'a> {
    pub path: Cow<'a, str>,
    pub text: Cow<'a, str>,
    pub code: Cow<'a, str>,
}

impl<'a> Src<'a> {
    /// A file given as text, its comments blanked here.
    pub fn owned(path: &str, text: &str) -> Src<'a> {
        Src {
            path: Cow::Owned(path.to_string()),
            text: Cow::Owned(text.to_string()),
            code: Cow::Owned(strip(text, Literals::Keep)),
        }
    }
}

/// The body of a constant of `shape`, comments stripped; the `SystemExit` text when it is not
/// there.
fn const_body(src: &str, name: &str, shape: &str) -> Result<String, String> {
    let re = Re::new(
        &format!(
            r"(?:pub )?const {}: {shape} = &\[(.*?)\n\];",
            pyre::escape(name)
        ),
        pyre::S,
    );
    match re.search(src) {
        Some(m) => Ok(strip(m.g(1), Literals::Keep)),
        None => Err(format!(
            "unhonoured-kind-evidence: FAIL -- {name} not found in the reader's source. A gate \
             that cannot find its subject must not report on it."
        )),
    }
}

fn parse_str_list(src: &str, name: &str) -> Result<Vec<String>, String> {
    Ok(STR_LITERAL.findall(&const_body(src, name, r"&\[&str\]")?))
}

fn parse_ledger(src: &str) -> Result<Vec<(String, String, String)>, String> {
    let body = const_body(
        src,
        "UNHONOURED_CITATION_LEDGER",
        r"&\[\(&str, &str, &str\)\]",
    )?;
    Ok(LEDGER_ROW
        .finditer(&body)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string(), m.g(3).to_string()))
        .collect())
}

type Group = (String, String, Vec<String>);

fn parse_groups(src: &str) -> Result<Vec<Group>, String> {
    let body = const_body(
        src,
        "UNHONOURED_BEYOND_GROUPS",
        r"&\[\(&str, &str, &\[&str\]\)\]",
    )?;
    Ok(GROUP_ROW
        .finditer(&body)
        .iter()
        .map(|m| {
            (
                m.g(1).to_string(),
                m.g(2).to_string(),
                STR_LITERAL.findall(m.g(3)),
            )
        })
        .collect())
}

fn beyond_doc(src: &str) -> Result<String, String> {
    BEYOND_DOC
        .search(src)
        .map(|m| m.g(1).to_string())
        .ok_or_else(|| {
            "unhonoured-kind-evidence: FAIL -- no doc comment found above UNHONOURED_BEYOND_WZ; \
             the anchor/prose tie cannot be checked"
                .to_string()
        })
}

fn enumerating_consts(src: &str) -> Vec<String> {
    let names: BTreeSet<String> = CONST_NAME
        .finditer(src)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect();
    names.into_iter().collect()
}

fn is_enumerator(code: &str, consts: &[String]) -> bool {
    consts.iter().any(|name| code.contains(name.as_str()))
}

fn word_or_sep(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/')
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `text[i..j]` is a whole path token rather than part of a longer one.
fn boundary_ok(text: &str, i: usize, j: usize) -> bool {
    let before = text[..i].chars().next_back().unwrap_or(' ');
    let mut rest = text[j..].chars();
    let after = rest.next().unwrap_or(' ');
    if word_or_sep(before) || word(after) {
        return false;
    }
    !(SEPARATORS.contains(&after) && rest.next().is_some_and(word))
}

/// Whether `text` disclaims exactly `key`, as a whole token.
fn disclaimer(text: &str, key: &str) -> bool {
    let needle = format!("{DISCLAIMER} {key}");
    find_all(text, &needle).into_iter().any(|pos| {
        let next = text[pos + needle.len()..].chars().next().unwrap_or(' ');
        !word_or_sep(next)
    })
}

/// Every place `needle` starts in `text`, overlapping ones too (`str.find(needle, pos + 1)`
/// in a loop).
fn find_all(text: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = text.get(from..).and_then(|rest| rest.find(needle)) {
        let pos = from + found;
        out.push(pos);
        from = pos + text[pos..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// One site: a file, a 1-based line and the line's text.
type Site = (String, usize, String);

/// Every site where a file of `files` spells each key; each key's sites sorted.
fn citations_all(keys: &[String], files: &[&Src]) -> BTreeMap<String, Vec<Site>> {
    let mut forms: Vec<(String, String)> = Vec::new();
    for key in keys {
        let mut spellings = vec![key.clone()];
        for sep in SEPARATORS {
            let form = key.replace('/', &sep.to_string());
            if !spellings.contains(&form) {
                spellings.push(form);
            }
        }
        for form in spellings {
            match forms.iter_mut().find(|(f, _)| *f == form) {
                Some(slot) => slot.1 = key.clone(),
                None => forms.push((form, key.clone())),
            }
        }
    }
    let mut sorted: Vec<&&Src> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let per_file: Vec<Vec<(usize, Site)>> = par(&sorted, |src| file_sites(src, &forms));
    let mut out: BTreeMap<String, Vec<Site>> =
        keys.iter().map(|k| (k.clone(), Vec::new())).collect();
    for sites in per_file {
        for (form, site) in sites {
            let hits = out.entry(forms[form].1.clone()).or_default();
            if hits
                .last()
                .is_none_or(|last| (&last.0, last.1) != (&site.0, site.1))
            {
                hits.push(site);
            }
        }
    }
    for hits in out.values_mut() {
        hits.sort();
    }
    out
}

/// The sites one file holds, each with the index of the form that found it, in the order the
/// forms are tried.
fn file_sites(src: &Src, forms: &[(String, String)]) -> Vec<(usize, Site)> {
    let text = src.text.as_ref();
    let present: Vec<usize> = (0..forms.len())
        .filter(|f| text.contains(forms[*f].0.as_str()))
        .collect();
    if present.is_empty() {
        return Vec::new();
    }
    let lines = py::splitlines(text);
    // Python's own arithmetic: each line's start, in characters, as one past the end of the
    // line before, whatever broke it.
    let mut starts: Vec<usize> = Vec::with_capacity(lines.len());
    let mut at = 0;
    for line in &lines {
        starts.push(at);
        at += line.chars().count() + 1;
    }
    let mut out = Vec::new();
    for f in present {
        let form = forms[f].0.as_str();
        for pos in find_all(text, form) {
            if !boundary_ok(text, pos, pos + form.len()) {
                continue;
            }
            let chars = text[..pos].chars().count();
            let i = starts.partition_point(|s| *s <= chars) as isize - 1;
            let line = usize::try_from(i)
                .ok()
                .and_then(|i| lines.get(i))
                .map_or_else(String::new, |l| l.to_string());
            out.push((f, (src.path.to_string(), (i + 1) as usize, line)));
        }
    }
    out
}

/// `f` over each item, spread over the cores, in the items' order.
fn par<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len().max(1));
    if workers <= 1 {
        return items.iter().map(&f).collect();
    }
    let chunk = items.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(&f).collect::<Vec<R>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a worker does not panic"))
            .collect()
    })
}

/// The files that say nothing about what wz's engine honours, with the reason of each.
fn set_aside(files: &[Src], manifests: &[(String, String)]) -> BTreeMap<String, &'static str> {
    let mut aside = BTreeMap::new();
    for src in files {
        let head = py::splitlines(&src.text)
            .into_iter()
            .take(40)
            .collect::<Vec<_>>()
            .join("\n");
        if DERIVED_FROM_UPSTREAM.search(&head).is_some() {
            aside.insert(src.path.to_string(), "derived from upstream's file");
        }
    }
    for (manifest, text) in manifests {
        if UPSTREAM_PACKAGE.search(text).is_some() {
            let tree = match manifest.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/"),
                None => format!("{manifest}/"),
            };
            for src in files {
                if src.path.starts_with(&tree) {
                    aside
                        .entry(src.path.to_string())
                        .or_insert("drives upstream's crate beside wz's");
                }
            }
        }
    }
    aside
}

/// The whole judgement, as (failures, report lines); Err is the text a `SystemExit` ends the
/// script with.
fn audit(src: &str, files: &[&Src]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut failures = Vec::new();
    let mut report = Vec::new();
    let consts = enumerating_consts(src);
    if consts.len() < 3 {
        failures.push(format!(
            "only {} `UNHONOURED_*` constant(s) found in the reader's source ({}) — the \
             enumerator exclusion is derived from that set, and a broken derivation would let \
             the definition site count as a citation of every key",
            consts.len(),
            py_str_list(&consts)
        ));
        return Ok((failures, report));
    }
    let whole = parse_str_list(src, WHOLE)?;
    let beyond = parse_str_list(src, BEYOND)?;
    let gap = parse_str_list(src, READER_GAP)?;
    let kinds = parse_str_list(src, "UNHONOURED_CITATION_KINDS")?;
    let ledger = parse_ledger(src)?;
    for (name, empty) in [
        (WHOLE, whole.is_empty()),
        (BEYOND, beyond.is_empty()),
        ("UNHONOURED_CITATION_KINDS", kinds.is_empty()),
        ("UNHONOURED_CITATION_LEDGER", ledger.is_empty()),
    ] {
        if empty {
            failures.push(format!(
                "{name} parsed EMPTY — a zero population reports green"
            ));
        }
    }
    if !failures.is_empty() {
        return Ok((failures, report));
    }
    let swept: Vec<&Src> = files
        .iter()
        .copied()
        .filter(|f| !is_enumerator(&f.code, &consts))
        .collect();
    let excluded = files.len() - swept.len();
    if excluded == 0 {
        failures.push(
            "no file was excluded as an enumerator — the definition site itself spells every \
             key, so a sweep that keeps it reports every key as cited and this gate would grade \
             nothing"
                .to_string(),
        );
    }
    if swept.is_empty() {
        failures.push("no file left to sweep after the enumerator exclusion".to_string());
    }
    if !failures.is_empty() {
        return Ok((failures, report));
    }
    let cited: BTreeMap<String, Vec<Site>> = citations_all(&whole, &swept)
        .into_iter()
        .filter(|(_, sites)| !sites.is_empty())
        .collect();
    if cited.is_empty() {
        failures.push(
            "no unhonoured key is named anywhere in wz's source — the sweep found nothing to \
             grade, which is a broken sweep, not a clean tree"
                .to_string(),
        );
        return Ok((failures, report));
    }
    let mut rows: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (key, kind, anchor) in &ledger {
        rows.insert(key.clone(), (kind.clone(), anchor.clone()));
    }
    for (key, sites) in &cited {
        if !rows.contains_key(key) {
            let shown: Vec<String> = sites
                .iter()
                .take(3)
                .map(|(p, n, _)| format!("{p}:{n}"))
                .collect();
            failures.push(format!(
                "{key}: wz's source names it ({} site(s): {}) and UNHONOURED_CITATION_LEDGER does \
                 not say why that naming is not proof wz honours it",
                sites.len(),
                shown.join(", ")
            ));
        }
    }
    for key in rows.keys() {
        if !cited.contains_key(key) {
            failures.push(format!(
                "{key}: carries a citation row and wz's source does not name it — a verdict about \
                 evidence that is gone"
            ));
        }
    }
    let text_of = |path: &str| {
        swept
            .iter()
            .find(|f| f.path == path)
            .map_or("", |f| f.text.as_ref())
    };
    let holders_of = |anchor: &str| -> Vec<String> {
        let mut holders: Vec<String> = swept
            .iter()
            .filter(|f| f.code.contains(anchor))
            .map(|f| f.path.to_string())
            .collect();
        holders.sort();
        holders
    };
    for (key, (kind, anchor)) in &rows {
        let Some(sites) = cited.get(key) else {
            continue;
        };
        if !kinds.contains(kind) {
            failures.push(format!(
                "{key}: kind `{kind}` is not one of {} — this gate dispatches on that word and \
                 will not guess",
                py_str_list(&kinds)
            ));
        } else if kind == "wz-has-it" || kind == "not-this-key" {
            let holders = holders_of(anchor);
            if holders.is_empty() {
                failures.push(format!(
                    "{key}: kind `{kind}` names `{anchor}`, and no wz source file has it in CODE. \
                     Prose is not a mechanism — an anchor that survives only in a comment is the \
                     shape this row is supposed to rule out"
                ));
            } else if kind == "not-this-key" {
                let citing: BTreeSet<&str> = sites.iter().map(|(p, _, _)| p.as_str()).collect();
                let meeting: Vec<String> = holders
                    .into_iter()
                    .filter(|h| citing.contains(h.as_str()))
                    .collect();
                if meeting.is_empty() {
                    failures.push(format!(
                        "{key}: kind `not-this-key` names `{anchor}`, and no single file both \
                         holds that anchor in code and cites the key. The disclaimer has nowhere \
                         to live where it could be judged, which means the row cannot be checked"
                    ));
                } else if !meeting.iter().any(|p| disclaimer(text_of(p), key)) {
                    failures.push(format!(
                        "{key}: kind `not-this-key` claims `{anchor}` is about something else, and \
                         none of {} says so. Write `{DISCLAIMER} {key}` beside the mechanism — the \
                         claim has to be made where the code that would honour the key is, not \
                         only in the reader's own table",
                        py_str_list(&meeting)
                    ));
                }
            }
        } else if kind == "asserted-ignored" {
            let needle = anchor.to_lowercase();
            if !sites
                .iter()
                .any(|(_, _, line)| line.to_lowercase().contains(&needle))
            {
                failures.push(format!(
                    "{key}: kind `asserted-ignored` claims a citing line also says `{anchor}`, and \
                     none of the {} citing line(s) does",
                    sites.len()
                ));
            }
        } else if kind == "foreign-node-config" {
            let citing: BTreeSet<&str> = sites.iter().map(|(p, _, _)| p.as_str()).collect();
            let without: Vec<&str> = citing
                .into_iter()
                .filter(|p| !text_of(p).contains(anchor.as_str()))
                .collect();
            if !without.is_empty() {
                failures.push(format!(
                    "{key}: kind `foreign-node-config` claims every citing file drives a \
                     `{anchor}`, and {} does not: {}",
                    without.len(),
                    without.join(", ")
                ));
            }
        }
    }
    for kind in &kinds {
        let members: Vec<&str> = rows
            .iter()
            .filter(|(k, (kd, _))| kd == kind && cited.contains_key(*k))
            .map(|(k, _)| k.as_str())
            .collect();
        if members.is_empty() && !(kind == "wz-has-it" && gap.is_empty()) {
            failures.push(format!(
                "citation kind `{kind}` has no cited row — an unexercised branch is not coverage"
            ));
        }
        report.push(format!(
            "  {kind}: {} key(s) {}",
            members.len(),
            py_str_list(&members)
        ));
    }
    let groups = parse_groups(src)?;
    if groups.is_empty() {
        failures.push(
            "UNHONOURED_BEYOND_GROUPS parsed EMPTY — every 'wz cannot act on this' would then \
             rest on nothing and this half would pass silently"
                .to_string(),
        );
    } else {
        let doc = beyond_doc(src)?;
        for (need, anchor, keys) in &groups {
            if keys.is_empty() {
                failures.push(format!("group `{anchor}` ({need}) holds no key"));
            }
            let holders = holders_of(anchor);
            if !holders.is_empty() {
                failures.push(format!(
                    "group `{anchor}` claims wz has no {need}, and wz's CODE has `{anchor}` at {} \
                     file(s): {}. Either wz grew the thing — in which case these {} key(s) are \
                     reader gaps, not keys wz cannot act on — or the anchor names the wrong thing",
                    holders.len(),
                    holders[..holders.len().min(3)].join(", "),
                    keys.len()
                ));
            }
            if !doc.contains(anchor.as_str()) {
                failures.push(format!(
                    "group `{anchor}` ({need}) is not named in UNHONOURED_BEYOND_WZ's own doc — \
                     the sentence a human reads and the claim the gate checks would then be free \
                     to disagree"
                ));
            }
        }
        report.push(format!(
            "  beyond-wz groups: {} group(s) accounting for {} key(s), each anchored on a name \
             absent from wz's code",
            groups.len(),
            groups.iter().map(|g| g.2.len()).sum::<usize>()
        ));
        for (need, anchor, keys) in &groups {
            report.push(format!("    {anchor}: {} key(s) — {need}", keys.len()));
        }
    }
    let uncited = whole.iter().filter(|k| !cited.contains_key(*k)).count();
    report.push(format!(
        "  {uncited} unhonoured key(s) wz's source never names — the CITATION half says nothing \
         about those, which is why the group table above covers the beyond-wz side by \
         construction instead (item 540)"
    ));
    report.insert(
        0,
        format!(
            "unhonoured-kind-evidence: {} unhonoured key(s) ({} beyond wz, {} reader gap); {} \
             file(s) swept, {excluded} excluded as enumerator(s); {} key(s) named by wz's \
             source, {} verdict(s) recorded",
            whole.len(),
            beyond.len(),
            gap.len(),
            swept.len(),
            cited.len(),
            ledger.len()
        ),
    );
    Ok((failures, report))
}

/// CPython's `str` of the `UnicodeDecodeError` a strict UTF-8 read of `bytes` raises.
pub(crate) fn decode_error(bytes: &[u8], error: std::str::Utf8Error) -> String {
    let at = error.valid_up_to();
    let byte = bytes[at];
    match error.error_len() {
        None if bytes.len() - at > 1 => format!(
            "'utf-8' codec can't decode bytes in position {at}-{}: unexpected end of data",
            bytes.len() - 1
        ),
        None => format!(
            "'utf-8' codec can't decode byte 0x{byte:02x} in position {at}: unexpected end of data"
        ),
        Some(_) => {
            let why = if (0xc2..=0xf4).contains(&byte) {
                "invalid continuation byte"
            } else {
                "invalid start byte"
            };
            format!("'utf-8' codec can't decode byte 0x{byte:02x} in position {at}: {why}")
        }
    }
}

fn run(cx: &Context, verbose: bool) -> Report {
    let fail = |message: String| Report::refused(message);
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(format!("unhonoured-kind-evidence: FAIL -- {e}")),
    };
    let tracked: Vec<&str> = corpus
        .entries()
        .iter()
        .filter(|(path, entry)| entry.is_blob() && path.ends_with(".rs"))
        .map(|(path, _)| path.as_str())
        .collect();
    if tracked.is_empty() {
        return fail(
            "unhonoured-kind-evidence: FAIL -- `git ls-files '*.rs'` came back empty; the sweep \
             has no population"
                .to_string(),
        );
    }
    let mut files: Vec<Src> = Vec::with_capacity(tracked.len());
    for rel in tracked {
        let Some(file) = corpus.file(rel) else {
            continue;
        };
        let read = file
            .bytes()
            .and_then(|bytes| file.stripped(Literals::Keep).map(|code| (bytes, code)));
        let (bytes, code) = match read {
            Ok(read) => read,
            Err(e) => {
                return fail(format!(
                    "unhonoured-kind-evidence: FAIL -- cannot read {rel}: {e}"
                ))
            }
        };
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => {
                return fail(format!(
                    "unhonoured-kind-evidence: FAIL -- cannot read {rel}: {}",
                    decode_error(bytes, e)
                ))
            }
        };
        let text = if text.contains('\r') {
            Cow::Owned(py::universal_newlines(text))
        } else {
            Cow::Borrowed(text)
        };
        files.push(Src {
            path: Cow::Borrowed(rel),
            text,
            code: Cow::Borrowed(code),
        });
    }
    let manifests: Vec<(String, String)> = corpus
        .entries()
        .iter()
        .filter(|(path, entry)| {
            entry.is_blob() && path.starts_with("conformance/") && path.ends_with("Cargo.toml")
        })
        .filter_map(|(path, _)| {
            let text = corpus.text(path).ok().flatten()?;
            Some((path.clone(), py::universal_newlines(text)))
        })
        .collect();
    let aside = set_aside(&files, &manifests);
    let kept: Vec<&Src> = files
        .iter()
        .filter(|f| !aside.contains_key(f.path.as_ref()))
        .collect();
    let Some(src) = files.iter().find(|f| f.path == SOURCE) else {
        return fail(format!(
            "FileNotFoundError: [Errno 2] No such file or directory: {}",
            py_str(&format!("{}/{SOURCE}", cx.root().display()))
        ));
    };
    let (failures, lines) = match audit(&src.text, &kept) {
        Ok(result) => result,
        Err(exit) => return fail(exit),
    };
    let mut report = Report::default();
    let derived = aside.values().filter(|r| r.starts_with("derived")).count();
    let driving = aside.values().filter(|r| r.starts_with("drives")).count();
    report.out(format!(
        "unhonoured-kind-evidence: {} file(s) set aside as upstream's own or as tests that drive \
         upstream's crate beside wz's ({derived} derived, {driving} driving)",
        aside.len()
    ));
    for line in lines {
        report.out(line);
    }
    if verbose {
        let consts = enumerating_consts(&src.text);
        let swept: Vec<&Src> = kept
            .iter()
            .copied()
            .filter(|f| !is_enumerator(&f.code, &consts))
            .collect();
        let ledger = match parse_ledger(&src.text) {
            Ok(ledger) => ledger,
            Err(exit) => {
                report.err(exit);
                report.code = 1;
                return report;
            }
        };
        for (key, kind, anchor) in ledger {
            let sites = citations_all(std::slice::from_ref(&key), &swept)
                .remove(&key)
                .unwrap_or_default();
            report.out(format!("  {key} [{kind} <- {anchor}]"));
            for (p, n, _) in sites.iter().take(6) {
                report.out(format!("      {p}:{n}"));
            }
            if sites.len() > 6 {
                report.out(format!("      ... {} more site(s)", sites.len() - 6));
            }
        }
    }
    if !failures.is_empty() {
        report.err("unhonoured-kind-evidence FAIL:");
        for line in failures {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UnhonouredKindEvidence;

/// The gate.
pub struct UnhonouredKindEvidence;

impl Gate for UnhonouredKindEvidence {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify unhonoured_kind_evidence_gate")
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
        run(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        run(cx, args.flag("verbose"))
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const FIXTURE_SRC: &str = r#"
pub const UNHONOURED_UPSTREAM_CONFIG_KEYS: &[&str] = &[
    "aa/bb",
    "cc/dd",
    "ee",
    "ff/gg",
    "hh/ii",
];

/// The keys wz cannot act on, grouped below.
///
/// * `cc/dd`, `ee` — a thing wz has no counterpart for (`MissingThingOne`).
/// * `ff/gg`, `hh/ii` — another one (`MissingThingTwo`).
pub const UNHONOURED_BEYOND_WZ: &[&str] = &[
    // "aa/bb" is quoted HERE, in a comment, to keep the reader honest.
    "cc/dd",
    "ee",
    "ff/gg",
    "hh/ii",
];

pub const UNHONOURED_BEYOND_GROUPS: &[(&str, &str, &[&str])] = &[
    ("a thing wz has no counterpart for", "MissingThingOne", &["cc/dd", "ee"]),
    (
        "another one",
        "MissingThingTwo",
        &["ff/gg", "hh/ii"],
    ),
];

pub const UNHONOURED_READER_GAP: &[&str] = &[
    "aa/bb",
];

pub const UNHONOURED_CITATION_KINDS: &[&str] = &[
    "asserted-ignored",
    "foreign-node-config",
    "not-this-key",
    "wz-has-it",
];

pub const UNHONOURED_CITATION_LEDGER: &[(&str, &str, &str)] = &[
    ("aa/bb", "wz-has-it", "set_aa_bb"),
    ("cc/dd", "not-this-key", "OtherThing"),
    ("ee", "asserted-ignored", "ignored"),
    (
        "ff/gg",
        "foreign-node-config",
        "zenohd",
    ),
];
"#;

const OTHER_NO_DISCLAIMER: &str =
    "/// Matches zenoh's `cc.dd` default, by a mechanism of our own.\npub struct OtherThing;\n";

fn fixture_files() -> Vec<(String, String)> {
    [
        ("src/reader.rs", FIXTURE_SRC),
        (
            "tests/enumerate.rs",
            "use crate::UNHONOURED_UPSTREAM_CONFIG_KEYS;\nfn all() { let _ = [\"aa/bb\", \"cc/dd\", \"ee\", \"ff/gg\", \"hh/ii\"]; }\n",
        ),
        (
            "src/gossip.rs",
            "/// Answers `aa.bb`; carried in `UNHONOURED_READER_GAP` until the\n/// reader learns it.\npub fn set_aa_bb() {}\n",
        ),
        (
            "src/other.rs",
            "/// Matches zenoh's `cc.dd` default, by a mechanism of our own.\n/// NOT-THIS-KEY: cc/dd\npub struct OtherThing;\n",
        ),
        ("src/args.rs", "fn t() { assert_eq!(out.ignored, vec![\"ee\"]); }\n"),
        ("tests/interop.rs", "fn t() { cmd.arg(\"ff/gg:1\"); run(\"zenohd\"); }\n"),
    ]
    .iter()
    .map(|(p, t)| (p.to_string(), t.to_string()))
    .collect()
}

/// `files[path] = text` of a dict: a path already there keeps its place.
fn with(mut files: Vec<(String, String)>, path: &str, text: &str) -> Vec<(String, String)> {
    match files.iter_mut().find(|(p, _)| p == path) {
        Some(slot) => slot.1 = text.to_string(),
        None => files.push((path.to_string(), text.to_string())),
    }
    files
}

struct Arm {
    name: &'static str,
    src: String,
    files: Vec<(String, String)>,
    want_fail: Option<&'static str>,
}

fn arm(
    name: &'static str,
    src: String,
    files: Vec<(String, String)>,
    want_fail: Option<&'static str>,
) -> Arm {
    Arm {
        name,
        src,
        files,
        want_fail,
    }
}

fn base() -> String {
    FIXTURE_SRC.to_string()
}

fn arms() -> Vec<Arm> {
    let mut arms = vec![arm("baseline", base(), fixture_files(), None)];
    arms.push(arm(
        "cited key with no verdict",
        base(),
        with(
            fixture_files(),
            "src/extra.rs",
            "/// Mentions `hh.ii` in passing.\npub fn x() {}\n",
        ),
        Some("hh/ii"),
    ));
    arms.push(arm(
        "verdict for an unnamed key",
        FIXTURE_SRC.replace(
            "    (\"cc/dd\", \"not-this-key\", \"OtherThing\"),",
            "    (\"cc/dd\", \"not-this-key\", \"OtherThing\"),\n    (\"hh/ii\", \"not-this-key\", \"OtherThing\"),",
        ),
        fixture_files(),
        Some("hh/ii"),
    ));
    arms.push(arm(
        "wz-has-it anchor absent",
        FIXTURE_SRC.replace(
            "\"wz-has-it\", \"set_aa_bb\"",
            "\"wz-has-it\", \"set_zz_zz\"",
        ),
        fixture_files(),
        Some("set_zz_zz"),
    ));
    arms.push(arm(
        "wz-has-it anchor only in prose",
        base(),
        with(
            fixture_files(),
            "src/gossip.rs",
            "/// Answers `aa.bb`; carried in `UNHONOURED_READER_GAP`. The mechanism\n/// used to be `set_aa_bb`, which no longer exists.\npub fn something_else() {}\n",
        ),
        Some("set_aa_bb"),
    ));
    arms.push(arm(
        "not-this-key anchor absent",
        FIXTURE_SRC.replace(
            "\"not-this-key\", \"OtherThing\"",
            "\"not-this-key\", \"GoneThing\"",
        ),
        fixture_files(),
        Some("GoneThing"),
    ));
    arms.push(arm(
        "asserted-ignored word off the citing line",
        base(),
        with(
            fixture_files(),
            "src/args.rs",
            "fn t() {\n    assert_eq!(out.ignored,\n        vec![\"ee\"]);\n}\n",
        ),
        Some("asserted-ignored"),
    ));
    arms.push(arm(
        "foreign-node-config with a local citing file",
        base(),
        with(
            fixture_files(),
            "src/local.rs",
            "/// We honour `ff/gg` here, actually.\npub fn y() {}\n",
        ),
        Some("src/local.rs"),
    ));
    arms.push(arm(
        "unknown kind",
        FIXTURE_SRC.replace(
            "\"cc/dd\", \"not-this-key\"",
            "\"cc/dd\", \"probably-fine\"",
        ),
        fixture_files(),
        Some("probably-fine"),
    ));
    arms.push(arm(
        "kind with no member",
        FIXTURE_SRC.replace("    (\"ee\", \"asserted-ignored\", \"ignored\"),\n", ""),
        fixture_files(),
        Some("asserted-ignored"),
    ));
    arms.push(arm(
        "reader gap paid off",
        FIXTURE_SRC
            .replacen("\n    \"aa/bb\",", "", usize::MAX)
            .replace("    (\"aa/bb\", \"wz-has-it\", \"set_aa_bb\"),\n", ""),
        fixture_files(),
        None,
    ));
    arms.push(arm(
        "reader gap with its evidence gone",
        FIXTURE_SRC.replace("    (\"aa/bb\", \"wz-has-it\", \"set_aa_bb\"),\n", ""),
        fixture_files(),
        Some("aa/bb"),
    ));
    let enumerate = fixture_files()
        .into_iter()
        .find(|(p, _)| p == "tests/enumerate.rs")
        .map(|(_, t)| t.replace("use crate::UNHONOURED_UPSTREAM_CONFIG_KEYS;\n", ""))
        .unwrap_or_default();
    arms.push(arm(
        "nothing excluded as enumerator",
        base(),
        vec![("tests/enumerate.rs".to_string(), enumerate)],
        Some("enumerator"),
    ));
    arms.push(arm(
        "empty ledger",
        Re::new(
            r"pub const UNHONOURED_CITATION_LEDGER: &\[\(&str, &str, &str\)\] = &\[.*?\n\];",
            pyre::S,
        )
        .sub_str(
            FIXTURE_SRC,
            "pub const UNHONOURED_CITATION_LEDGER: &[(&str, &str, &str)] = &[\n];",
        ),
        fixture_files(),
        Some("EMPTY"),
    ));
    arms.push(arm(
        "not-this-key with no disclaimer",
        base(),
        with(fixture_files(), "src/other.rs", OTHER_NO_DISCLAIMER),
        Some("cc/dd"),
    ));
    arms.push(arm(
        "disclaimer away from the mechanism",
        base(),
        with(
            with(fixture_files(), "src/other.rs", OTHER_NO_DISCLAIMER),
            "src/elsewhere.rs",
            "// NOT-THIS-KEY: cc/dd\npub fn unrelated() {}\n",
        ),
        Some("cc/dd"),
    ));
    arms.push(arm(
        "disclaimer names a longer key",
        base(),
        with(
            fixture_files(),
            "src/other.rs",
            "/// Matches zenoh's `cc.dd` default, by a mechanism of our own.\n/// NOT-THIS-KEY: cc/ddd\npub struct OtherThing;\n",
        ),
        Some("cc/dd"),
    ));
    arms.push(arm(
        "wz grew the thing a group says it lacks",
        base(),
        with(
            fixture_files(),
            "src/grew_it.rs",
            "pub struct MissingThingOne;\n",
        ),
        Some("MissingThingOne"),
    ));
    arms.push(arm(
        "anchor only in prose stays absent",
        base(),
        with(
            fixture_files(),
            "src/mentions.rs",
            "/// One day we may want a `MissingThingOne`.\npub fn z() {}\n",
        ),
        None,
    ));
    arms.push(arm(
        "anchor missing from the beyond doc",
        FIXTURE_SRC.replace(
            "/// * `ff/gg`, `hh/ii` — another one (`MissingThingTwo`).\n",
            "",
        ),
        fixture_files(),
        Some("MissingThingTwo"),
    ));
    arms.push(arm(
        "empty group table",
        Re::new(
            r"pub const UNHONOURED_BEYOND_GROUPS: &\[\(&str, &str, &\[&str\]\)\] = &\[.*?\n\];",
            pyre::S,
        )
        .sub_str(
            FIXTURE_SRC,
            "pub const UNHONOURED_BEYOND_GROUPS: &[(&str, &str, &[&str])] = &[\n];",
        ),
        fixture_files(),
        Some("EMPTY"),
    ));
    arms.push(arm(
        "group with no keys",
        FIXTURE_SRC.replace("&[\"ff/gg\", \"hh/ii\"],", "&[],"),
        fixture_files(),
        Some("holds no key"),
    ));
    arms
}

/// The failures `audit` gives over a fixture; Err is a `SystemExit`.
fn audit_fixture(src: &str, files: &[(String, String)]) -> Result<Vec<String>, String> {
    let srcs: Vec<Src> = files.iter().map(|(p, t)| Src::owned(p, t)).collect();
    let refs: Vec<&Src> = srcs.iter().collect();
    audit(src, &refs).map(|(failures, _)| failures)
}

/// One arm, as the script prints it: whether it behaved as claimed.
fn run_arm(report: &mut Report, a: &Arm) -> Result<bool, String> {
    let failures = audit_fixture(&a.src, &a.files)?;
    match a.want_fail {
        None => {
            let ok = failures.is_empty();
            report.out(format!(
                "  {} {}: expected clean",
                if ok { "ok  " } else { "FAIL" },
                a.name
            ));
            if !ok {
                for f in &failures {
                    report.out(format!("        {f}"));
                }
            }
            Ok(ok)
        }
        Some(want) => {
            let ok = failures.iter().any(|f| f.contains(want));
            report.out(format!(
                "  {} {}: expected a failure naming {}",
                if ok { "ok  " } else { "FAIL" },
                a.name,
                py_str(want)
            ));
            if !ok {
                report.out(format!("        got: {}", py_str_list(&failures)));
            }
            Ok(ok)
        }
    }
}

/// A fixture tree: each file's path and text.
type Files = Vec<(String, String)>;

/// The aside fixture: its sources and its manifests.
fn aside_fixture() -> (Files, Files) {
    let notice = "// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-config 1.10.1, file\n";
    let late = format!("{}// Derived from zenoh 1.10.1\n", "\n".repeat(60));
    let files = vec![
        (
            "crates/wz-zenoh-config/src/lib.rs".to_string(),
            format!("{notice}pub struct QosOverwriteItemConf;\n"),
        ),
        (
            "crates/wz-zenoh/src/keys.rs".to_string(),
            "pub struct OwnTable;\n".to_string(),
        ),
        ("crates/wz-zenoh/src/late.rs".to_string(), late),
        (
            "conformance/differential/tests/t.rs".to_string(),
            "// names `qos.network`\n".to_string(),
        ),
        (
            "conformance/other/tests/u.rs".to_string(),
            "// names `qos.network`\n".to_string(),
        ),
    ];
    let manifests = vec![
        (
            "conformance/differential/Cargo.toml".to_string(),
            "up = { package = \"zenoh\", version = \"=1.10.1\" }\n".to_string(),
        ),
        (
            "conformance/other/Cargo.toml".to_string(),
            "serde = \"1\"\n".to_string(),
        ),
    ];
    (files, manifests)
}

fn aside_holds() -> (bool, Vec<String>, Vec<String>) {
    let (files, manifests) = aside_fixture();
    let srcs: Vec<Src> = files.iter().map(|(p, t)| Src::owned(p, t)).collect();
    let got: Vec<String> = set_aside(&srcs, &manifests).into_keys().collect();
    let want = vec![
        "conformance/differential/tests/t.rs".to_string(),
        "crates/wz-zenoh-config/src/lib.rs".to_string(),
    ];
    (got == want, got, want)
}

fn selftest() -> Report {
    let mut report = Report::default();
    let arms = arms();
    report.out(format!(
        "unhonoured-kind-evidence selftest: {} arm(s)",
        arms.len()
    ));
    let mut passed = 0;
    for a in &arms {
        match run_arm(&mut report, a) {
            Ok(ok) => passed += usize::from(ok),
            Err(exit) => {
                report.err(exit);
                report.code = 1;
                return report;
            }
        }
    }
    let (aside_ok, got, want) = aside_holds();
    report.out(format!(
        "  {} set_aside: expected exactly {}{}",
        if aside_ok { "ok  " } else { "FAIL" },
        py_str_list(&want),
        if aside_ok {
            String::new()
        } else {
            format!(", got {}", py_str_list(&got))
        }
    ));
    passed += usize::from(aside_ok);
    let total = arms.len() + 1;
    report.out(format!("  {passed}/{total} arm(s) behaved as claimed"));
    report.code = u8::from(passed != total);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "unhonoured_kind_evidence_gate");
    }

    fn behaves(name: &str) {
        let arms = arms();
        let a = arms
            .iter()
            .find(|a| a.name == name)
            .expect("an arm of that name");
        let mut report = Report::default();
        let ok = run_arm(&mut report, a).expect("no SystemExit");
        assert!(ok, "{}", report.stdout);
    }

    #[test]
    fn unhonoured_kind_evidence_baseline_is_clean() {
        behaves("baseline");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_a_cited_key_with_no_verdict() {
        behaves("cited key with no verdict");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_a_verdict_for_an_unnamed_key() {
        behaves("verdict for an unnamed key");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_a_wz_has_it_anchor_absent_or_in_prose() {
        behaves("wz-has-it anchor absent");
        behaves("wz-has-it anchor only in prose");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_a_not_this_key_anchor_absent() {
        behaves("not-this-key anchor absent");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_asserted_ignored_off_the_citing_line() {
        behaves("asserted-ignored word off the citing line");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_a_foreign_node_config_with_a_local_citing_file() {
        behaves("foreign-node-config with a local citing file");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_an_unknown_kind_and_a_kind_with_no_member() {
        behaves("unknown kind");
        behaves("kind with no member");
    }

    #[test]
    fn unhonoured_kind_evidence_grades_the_reader_gap_paid_off_and_not() {
        behaves("reader gap paid off");
        behaves("reader gap with its evidence gone");
    }

    #[test]
    fn unhonoured_kind_evidence_refuses_nothing_excluded_and_an_empty_ledger() {
        behaves("nothing excluded as enumerator");
        behaves("empty ledger");
    }

    #[test]
    fn unhonoured_kind_evidence_holds_the_disclaimer() {
        behaves("not-this-key with no disclaimer");
        behaves("disclaimer away from the mechanism");
        behaves("disclaimer names a longer key");
    }

    #[test]
    fn unhonoured_kind_evidence_holds_the_group_mirror() {
        behaves("wz grew the thing a group says it lacks");
        behaves("anchor only in prose stays absent");
        behaves("anchor missing from the beyond doc");
        behaves("empty group table");
        behaves("group with no keys");
    }

    #[test]
    fn unhonoured_kind_evidence_sets_aside_derived_and_driving_files_only() {
        let (ok, got, want) = aside_holds();
        assert!(ok, "{got:?} != {want:?}");
    }

    #[test]
    fn unhonoured_kind_evidence_selftest_passes_every_arm() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert!(report
            .stdout
            .starts_with("unhonoured-kind-evidence selftest: 22 arm(s)\n"));
        assert!(report
            .stdout
            .ends_with("  23/23 arm(s) behaved as claimed\n"));
    }

    #[test]
    fn unhonoured_kind_evidence_counts_a_line_once_and_finds_whole_tokens_only() {
        let lines_of = |text: &str| -> Vec<usize> {
            let a = Src::owned("a.rs", text);
            let found = citations_all(&["aa/bb".to_string()], &[&a]);
            found["aa/bb"].iter().map(|(_, n, _)| *n).collect()
        };
        assert_eq!(
            lines_of("x aa/bb aa/bb\naa/bb_c x/aa/bb aa/bb/c aa/bb.\n"),
            [1, 2]
        );
        // Two spellings on one line: one site per spelling, as Python counts them when its
        // set of spellings yields the slash form first.
        assert_eq!(lines_of("x aa/bb aa.bb\naa/bb.\n"), [1, 1, 2]);
        assert!(disclaimer("NOT-THIS-KEY: cc/dd, and", "cc/dd"));
        // A dot after the key continues a path, as in Python's `[A-Za-z0-9_./]`.
        assert!(!disclaimer("NOT-THIS-KEY: cc/dd.", "cc/dd"));
        assert!(!disclaimer("NOT-THIS-KEY: cc/ddd", "cc/dd"));
    }

    #[test]
    fn unhonoured_kind_evidence_words_a_decode_error_as_cpython() {
        let bytes = std::hint::black_box(b"ab\xffcd".as_slice());
        let e = std::str::from_utf8(bytes).unwrap_err();
        assert_eq!(
            decode_error(bytes, e),
            "'utf-8' codec can't decode byte 0xff in position 2: invalid start byte"
        );
        let bytes = std::hint::black_box(b"ab\xe2\x82".as_slice());
        let e = std::str::from_utf8(bytes).unwrap_err();
        assert_eq!(
            decode_error(bytes, e),
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data"
        );
    }
}
