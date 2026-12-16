// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `upstream-link-axis`: wz's per-link `is_streamed` / `is_reliable` must be upstream's, because
//! they answer upstream's accessors.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! upstream_link_axis_gate`, in place of its script. The script stays for the modules that import
//! it (`platform_surface_matrix`), until they are ported.
//!
//! The port of `scripts/lib/upstream_link_axis_gate.py`, whose docstring (the `-h` description
//! here too) states the two arms: the agreement arm reads the rows of wz's `LinkKind::facts` against
//! wz's doc table, and the oracle arm reads each upstream link crate's answers at the pinned
//! checkout ([`upstream_root`]) and skips, or with `--require` fails, when there is none.
//!
//! Deliberate differences:
//!
//! 1. The upstream crates are read through [`Corpus::external`]: a git checkout's tracked
//!    files, or every file under any other root; the script walks the disk, and needs
//!    `io/zenoh-links` to be a directory where this needs a file under it. Where a crate holds more than one `unicast.rs`, or more than
//!    one `lib.rs` or `mod.rs`, they are read in path order; the script reads them in the order
//!    the directory lists them, which the file system decides.
//! 2. A file read as text that is not UTF-8 is decoded with replacement, as the script reads the
//!    upstream crates; the script raises on wz's own `link.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{decode_replace, strip, strip_chars, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::pinned;
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/link.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// wz's link module, whose table of kinds and doc table this grades.
const WZ_LINK: &str = "crates/wz-session-core/src/link.rs";

/// Where the upstream link crates are, under the checkout.
const LINKS: &str = "io/zenoh-links";

/// Each wz kind: its row in wz's doc table, the upstream link crate it stands for, and the arms
/// of that crate's `match` it stands for (none: the crate answers with a constant). No crate is
/// a link of wz's own that upstream has no link of (`dtls`): no upstream answer specifies it, so
/// the agreement arm alone grades it.
type Kind = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static [&'static str]>,
);

const KINDS: [Kind; 12] = [
    ("Tcp", "tcp", Some("tcp"), None),
    (
        "Udp",
        "udp",
        Some("udp"),
        Some(&["Connected", "Unconnected"]),
    ),
    (
        "UdpReliable",
        "udp-reliable",
        Some("udp"),
        Some(&["Reliable"]),
    ),
    ("Tls", "tls", Some("tls"), None),
    ("Quic", "quic", Some("quic"), None),
    ("QuicDatagram", "quic-datagram", Some("quic-datagram"), None),
    ("Serial", "serial", Some("serial"), None),
    ("Unixpipe", "unixpipe", Some("unixpipe"), None),
    (
        "UnixsockStream",
        "unixsock-stream",
        Some("unixsock-stream"),
        None,
    ),
    ("Vsock", "vsock", Some("vsock"), None),
    ("Ws", "ws", Some("ws"), None),
    ("Dtls", "dtls", None, None),
];

fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.0 == name)
}

static ENUM: LazyLock<Re> = LazyLock::new(|| Re::new(r"pub enum LinkKind \{(.*?)\n\}", pyre::S));
static NOT_A_VARIANT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(///|//|#\[).*$", pyre::M));
static VARIANT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*([A-Z][A-Za-z0-9]*)\s*,", pyre::M));
static FACTS: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"fn facts\(self\) -> KindFacts \{", pyre::NONE));
static FACT_ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:([A-Za-z_][A-Za-z0-9_]*)::)?([A-Za-z_][A-Za-z0-9_]*)\s*=>\s*KindFacts\s*\{([^{}]*)\}",
        pyre::S,
    )
});
static FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(streamed|reliable)\s*:\s*(true|false)\b", pyre::NONE));
static ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*///\s*\|\s*([a-z][a-z-]*)\s*\|\s*(true|false)\s*\|\s*(true|false|TRUE|FALSE)\s*\|",
        pyre::M | pyre::I,
    )
});
static CONSTANT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(super::|crate::)?IS_RELIABLE", pyre::NONE));
static ARM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"((?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*\(_\)",
            r"(?:\s*\|\s*(?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*\(_\))*)",
            r"\s*=>\s*(\{[^{}]*\}|[^,\n]+)",
        ),
        pyre::NONE,
    )
});
static ARM_VARIANT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"([A-Za-z_][A-Za-z0-9_]*)\(_\)", pyre::NONE));
static IS_RELIABLE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"IS_RELIABLE\s*:\s*bool\s*=\s*(true|false)\s*;", pyre::NONE));

/// Python's `str(bool)`.
fn b(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// The variants of `pub enum LinkKind`, in declaration order, doc comments and attributes
/// stripped first.
fn wz_kinds(text: &str) -> Vec<String> {
    let Some(m) = ENUM.search(text) else {
        return Vec::new();
    };
    let body = NOT_A_VARIANT.sub_str(m.g(1), "");
    VARIANT
        .finditer(&body)
        .iter()
        .map(|v| v.g(1).to_string())
        .collect()
}

/// The mapping must cover the enum exactly, and the enum must be read.
fn population_findings(kinds: &[String]) -> Vec<String> {
    if kinds.is_empty() {
        return vec![format!(
            "no `pub enum LinkKind` variant was read in {WZ_LINK}, so the gate's population is \
             ZERO -- that is a failed reading, not a clean grade"
        )];
    }
    let mut findings = Vec::new();
    let unmapped: Vec<&String> = kinds.iter().filter(|k| kind(k).is_none()).collect();
    if !unmapped.is_empty() {
        findings.push(format!(
            "`LinkKind` has {}, which `KINDS` does not map -- say which upstream link (and, where \
             it answers with a `match`, which arm) each one stands for, or it is graded against \
             nothing",
            py_str_list(&unmapped)
        ));
    }
    let stale: Vec<&str> = KINDS
        .iter()
        .map(|k| k.0)
        .filter(|k| !kinds.iter().any(|have| have == k))
        .collect();
    if !stale.is_empty() {
        findings.push(format!(
            "`KINDS` maps {}, which `LinkKind` does not have",
            py_str_list(&stale)
        ));
    }
    findings
}

/// Per kind, by the enum's variant names: whether it is streamed, and whether it is reliable.
type Axis = BTreeMap<String, bool>;

/// The body of `fn facts(self) -> KindFacts { ... }`, braces balanced.
fn facts_body(text: &str) -> Option<&str> {
    let start = FACTS.search(text)?.end();
    let mut depth = 1;
    for (i, c) in text[start..].char_indices() {
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        if depth == 0 {
            return Some(&text[start..start + i]);
        }
    }
    None
}

/// (streamed, reliable) per kind, from the rows of wz's `LinkKind::facts`, and the findings of
/// reading them.
///
/// Read from the code, never from the doc table: the table is the other half this gate compares
/// against, and deriving both from one of them is the shape that can never fail.
fn wz_axes(text: &str) -> (Axis, Axis, Vec<String>) {
    let kinds = wz_kinds(text);
    let mut findings = population_findings(&kinds);
    let mut streamed = Axis::new();
    let mut reliable = Axis::new();
    let Some(body) = facts_body(text) else {
        findings.push(format!(
            "`LinkKind::facts` was not found as a table of `KindFacts` rows in {WZ_LINK}; this \
             gate reads the answers out of that shape and cannot grade another"
        ));
        return (streamed, reliable, findings);
    };
    let rows = FACT_ROW.finditer(body);
    let named: Vec<&str> = rows
        .iter()
        .filter(|row| row.get(1) == Some("LinkKind"))
        .map(|row| row.g(2))
        .collect();
    // A table read as naming no kind is a failed reading, not an answer: every link would then
    // grade nothing, which is how an extractor whose pattern stopped matching the enum reports.
    if named.is_empty() {
        findings.push(
            "`facts` names no `LinkKind` variant -- the reading found nothing to grade, which \
             is not the same as every link being graded"
                .to_string(),
        );
    }
    let unknown: Vec<&str> = named
        .iter()
        .copied()
        .filter(|v| !kinds.iter().any(|k| k == v))
        .collect();
    if !unknown.is_empty() {
        findings.push(format!(
            "`facts` names {}, which `LinkKind` does not declare -- the table and the enum \
             disagree about what exists",
            py_str_list(&unknown)
        ));
    }
    for row in rows.iter().filter(|row| row.get(1) == Some("LinkKind")) {
        let kind = row.g(2);
        let mut answers: BTreeMap<&str, bool> = BTreeMap::new();
        for field in FIELD.finditer(row.g(3)) {
            answers.insert(field.g(1), field.g(2) == "true");
        }
        for (axis, out) in [("streamed", &mut streamed), ("reliable", &mut reliable)] {
            match answers.get(axis) {
                Some(&value) => {
                    out.insert(kind.to_string(), value);
                }
                None => findings.push(format!(
                    "`facts`'s row of `{kind}` states no `{axis}` literal; this gate reads \
                     `true` or `false` there and cannot grade another"
                )),
            }
        }
    }
    let rowless: Vec<&String> = kinds
        .iter()
        .filter(|k| !named.contains(&k.as_str()))
        .collect();
    if !named.is_empty() && !rowless.is_empty() {
        findings.push(format!(
            "`LinkKind` has {}, which `facts` has no row of",
            py_str_list(&rowless)
        ));
    }
    (streamed, reliable, findings)
}

/// The doc table, as its own reading of the same fact, keyed by row label.
fn wz_table(text: &str) -> BTreeMap<String, (bool, bool)> {
    let mut out = BTreeMap::new();
    for m in ROW.finditer(text) {
        let link = m.g(1);
        if link == "link" || link == "-" {
            continue;
        }
        out.insert(
            link.to_string(),
            (
                m.g(2).to_lowercase() == "true",
                m.g(3).to_lowercase() == "true",
            ),
        );
    }
    out
}

/// wz's code and wz's table must say the same thing, for every kind.
fn agreement_findings(text: &str) -> Vec<String> {
    let (streamed, reliable, mut findings) = wz_axes(text);
    if !findings.is_empty() {
        return findings;
    }
    let table = wz_table(text);
    if table.is_empty() {
        return vec![format!(
            "no `| link | streamed | reliable |` table was found in {WZ_LINK}, so the agreement \
             arm graded nothing while reporting clean"
        )];
    }
    let rows: BTreeMap<&str, &String> = streamed
        .keys()
        .filter_map(|k| kind(k).map(|mapped| (mapped.1, k)))
        .collect();
    let missing: Vec<&str> = rows
        .keys()
        .copied()
        .filter(|row| !table.contains_key(*row))
        .collect();
    if !missing.is_empty() {
        findings.push(format!(
            "the doc table does not list {}; every kind the enum has must have a row, or a wrong \
             arm can hide in the gap",
            py_str_list(&missing)
        ));
    }
    let extra: Vec<&String> = table
        .keys()
        .filter(|row| !rows.contains_key(row.as_str()))
        .collect();
    if !extra.is_empty() {
        findings.push(format!(
            "the doc table lists {}, which the enum has not",
            py_str_list(&extra)
        ));
    }
    for (row, &(want_s, want_r)) in &table {
        let Some(kind) = rows.get(row.as_str()) else {
            continue;
        };
        if streamed[*kind] != want_s {
            findings.push(format!(
                "`{row}`: the code says streamed={} and the doc table says {}",
                b(streamed[*kind]),
                b(want_s)
            ));
        }
        if reliable[*kind] != want_r {
            findings.push(format!(
                "`{row}`: the code says reliable={} and the doc table says {}",
                b(reliable[*kind]),
                b(want_r)
            ));
        }
    }
    findings
}

/// One upstream answer: a constant, or the answer of each variant arm of a `match`, in the order
/// the arms state them.
#[derive(Clone, Debug, PartialEq)]
enum Answer {
    Const(bool),
    Arms(Vec<(String, bool)>),
}

impl Answer {
    /// The answer of one arm; none for a constant or an arm the `match` does not have.
    fn arm(&self, arm: &str) -> Option<bool> {
        match self {
            Answer::Arms(arms) => arms.iter().find(|(a, _)| a == arm).map(|(_, v)| *v),
            Answer::Const(_) => None,
        }
    }
}

/// Python's `str()` of an answer.
fn shown(answer: Option<&Answer>) -> String {
    match answer {
        None => "None".to_string(),
        Some(Answer::Const(value)) => b(*value).to_string(),
        Some(Answer::Arms(arms)) => {
            let items: Vec<String> = arms
                .iter()
                .map(|(arm, value)| format!("{}: {}", py_str(arm), b(*value)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// The body of `fn <name>(&self) -> bool { ... }`, braces balanced.
fn fn_body(src: &str, name: &str) -> Option<String> {
    let head = Re::new(&format!(r"fn {name}\(&self\) -> bool \{{"), pyre::NONE);
    let start = head.search(src)?.end();
    let mut depth = 1;
    let mut end = start;
    for (i, c) in src[start..].char_indices() {
        if depth == 0 {
            break;
        }
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        end = start + i + c.len_utf8();
    }
    (depth == 0).then(|| src[start..end - 1].to_string())
}

fn resolve(expr: &str, is_reliable_const: Option<bool>) -> Option<bool> {
    let expr = strip(strip_chars(strip(expr), "{}"));
    let expr = strip(expr.trim_end_matches(','));
    match expr {
        "true" => Some(true),
        "false" => Some(false),
        _ if CONSTANT.fullmatch(expr).is_some() => is_reliable_const,
        _ => None,
    }
}

/// A literal, the crate's constant, or a `match` read arm by arm.
fn answer(body: Option<&str>, is_reliable_const: Option<bool>) -> Option<Answer> {
    let body = body?;
    if !body.contains("match") {
        return resolve(body, is_reliable_const).map(Answer::Const);
    }
    let mut arms: Vec<(String, bool)> = Vec::new();
    for m in ARM.finditer(body) {
        let resolved = resolve(m.g(2), is_reliable_const)?;
        for variant in ARM_VARIANT.finditer(m.g(1)) {
            let variant = variant.g(1);
            match arms.iter_mut().find(|(a, _)| a == variant) {
                Some(slot) => slot.1 = resolved,
                None => arms.push((variant.to_string(), resolved)),
            }
        }
    }
    (!arms.is_empty()).then_some(Answer::Arms(arms))
}

/// Each upstream link crate's two answers, by crate spelling.
type Upstream = BTreeMap<String, (Option<Answer>, Option<Answer>)>;

/// The text of a file of the checkout, as the script reads it.
fn text_of(corpus: &Corpus, path: &str) -> String {
    corpus
        .file(path)
        .and_then(|f| f.bytes().ok())
        .map(|bytes| universal_newlines(&decode_replace(bytes)))
        .unwrap_or_default()
}

/// Each upstream link crate's own two answers, read under `<checkout>/io/zenoh-links`;
/// `shown` is how the checkout is named.
fn upstream_axes(corpus: &Corpus, shown: &str) -> (Upstream, Vec<String>) {
    let mut crates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in corpus.files() {
        let Some(rest) = file
            .path()
            .strip_prefix(LINKS)
            .and_then(|r| r.strip_prefix('/'))
        else {
            continue;
        };
        let Some((dir, _)) = rest.split_once('/') else {
            continue;
        };
        if dir.starts_with("zenoh-link-") {
            crates
                .entry(dir.to_string())
                .or_default()
                .push(file.path().to_string());
        }
    }
    let named = |paths: &[String], name: &str| -> Vec<String> {
        paths
            .iter()
            .filter(|p| p.rsplit('/').next() == Some(name))
            .cloned()
            .collect()
    };
    let mut out = Upstream::new();
    for (dir, paths) in &crates {
        let spelling = dir["zenoh-link-".len()..].replace('_', "-");
        let unicast = named(paths, "unicast.rs");
        if unicast.is_empty() {
            continue;
        }
        let mut constant = None;
        for path in named(paths, "lib.rs").iter().chain(&named(paths, "mod.rs")) {
            if let Some(m) = IS_RELIABLE.search(&text_of(corpus, path)) {
                constant = Some(m.g(1) == "true");
                break;
            }
        }
        let mut streamed = None;
        let mut reliable = None;
        for path in &unicast {
            let src = text_of(corpus, path);
            if streamed.is_none() {
                streamed = answer(fn_body(&src, "is_streamed").as_deref(), constant);
            }
            if reliable.is_none() {
                reliable = answer(fn_body(&src, "is_reliable").as_deref(), constant);
            }
        }
        if reliable.is_none() {
            reliable = constant.map(Answer::Const);
        }
        out.insert(spelling, (streamed, reliable));
    }
    let mut findings = Vec::new();
    if out.is_empty() {
        findings.push(format!(
            "no link crate was read under `{shown}/{LINKS}`, so the oracle arm graded nothing \
             while reporting clean"
        ));
    }
    (out, findings)
}

/// wz's answers against each upstream link crate's, at the checkout `corpus`.
fn oracle_findings(text: &str, corpus: &Corpus, shown_root: &str) -> Vec<String> {
    let (streamed, reliable, findings) = wz_axes(text);
    if !findings.is_empty() {
        return findings;
    }
    let (up, mut findings) = upstream_axes(corpus, shown_root);
    if !findings.is_empty() {
        return findings;
    }
    let mut graded = 0;
    let mut covered: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for name in streamed.keys() {
        let Some(&(_, row, Some(crate_name), arms)) = kind(name) else {
            continue;
        };
        let Some((up_s, up_r)) = up.get(crate_name) else {
            findings.push(format!(
                "`{row}` stands for upstream `{crate_name}`, which has no link crate at this \
                 checkout, so wz's answer is graded against nothing"
            ));
            continue;
        };
        let matched =
            matches!(up_s, Some(Answer::Arms(_))) || matches!(up_r, Some(Answer::Arms(_)));
        let (Some(answer_s), Some(answer_r)) = (up_s, up_r) else {
            findings.push(format!(
                "`{crate_name}`'s upstream answer could not be read (streamed={}, reliable={}); an \
                 unreadable answer grades nothing",
                shown(up_s.as_ref()),
                shown(up_r.as_ref())
            ));
            continue;
        };
        match arms {
            Some(arms) if !matched => {
                findings.push(format!(
                    "`{row}` names upstream arm(s) {}, but upstream `{crate_name}` answers with \
                     constants (streamed={}, reliable={}). Map it to the crate, or the arm names \
                     stop grading a link for free",
                    py_str_list(arms),
                    shown(up_s.as_ref()),
                    shown(up_r.as_ref())
                ));
                continue;
            }
            None if matched => {
                findings.push(format!(
                    "upstream `{crate_name}` answers with a `match` on its variant and `{row}` \
                     names no arm; say which arm(s) wz's kind stands for"
                ));
                continue;
            }
            _ => {}
        }
        let pairs: Vec<(String, Option<bool>, Option<bool>)> = match arms {
            None => {
                let constant = |a: &Answer| match a {
                    Answer::Const(value) => Some(*value),
                    Answer::Arms(_) => None,
                };
                vec![(
                    crate_name.to_string(),
                    constant(answer_s),
                    constant(answer_r),
                )]
            }
            Some(arms) => arms
                .iter()
                .map(|arm| {
                    (
                        format!("{crate_name}::{arm}"),
                        answer_s.arm(arm),
                        answer_r.arm(arm),
                    )
                })
                .collect(),
        };
        for (place, want_s, want_r) in pairs {
            let (Some(want_s), Some(want_r)) = (want_s, want_r) else {
                findings.push(format!(
                    "`{row}` stands for `{place}`, which upstream's `match` does not have"
                ));
                continue;
            };
            graded += 1;
            if streamed[name] != want_s {
                findings.push(format!(
                    "`{row}`: wz says streamed={} and upstream `{place}` says {}. \
                     `z_link_is_streamed` is upstream's accessor, so upstream is the specification",
                    b(streamed[name]),
                    b(want_s)
                ));
            }
            if reliable[name] != want_r {
                findings.push(format!(
                    "`{row}`: wz says reliable={} and upstream `{place}` says {}. \
                     `z_link_reliability` is upstream's accessor, so upstream is the specification",
                    b(reliable[name]),
                    b(want_r)
                ));
            }
        }
        if let Some(arms) = arms {
            covered
                .entry(crate_name)
                .or_default()
                .extend(arms.iter().copied());
        }
    }
    for (crate_name, arms) in &covered {
        let mut up_arms: BTreeSet<&str> = BTreeSet::new();
        let (s, r) = &up[*crate_name];
        for answer in [s, r].into_iter().flatten() {
            if let Answer::Arms(found) = answer {
                up_arms.extend(found.iter().map(|(arm, _)| arm.as_str()));
            }
        }
        let uncovered: Vec<&str> = up_arms.difference(arms).copied().collect();
        if !uncovered.is_empty() {
            findings.push(format!(
                "upstream `{crate_name}` has variant arm(s) {} that no wz `LinkKind` stands for",
                py_str_list(&uncovered)
            ));
        }
    }
    if graded == 0 {
        findings.push(
            "the oracle arm graded ZERO answers -- a population that could never disagree"
                .to_string(),
        );
    }
    findings
}

/// The skip notice of a tree with no checkout and no `--require`.
const SKIPPED: &str = "  upstream-link-axis: the ORACLE arm (does wz agree with each upstream \
    link crate?) is SKIPPED -- no checkout of the pinned zenoh on this machine. The AGREEMENT arm \
    graded only; do not read it as 'wz agrees with upstream'.";

/// The checkout to grade against, as `(how it is named, its files)`: the pinned zenoh, when its
/// link crates are there.
type Checkout = (String, std::sync::Arc<Corpus>);

fn upstream_root(cx: &Context) -> Result<Option<Checkout>, String> {
    let Some(pin) = pinned(cx)? else {
        return Ok(None);
    };
    let corpus = pin.tree()?;
    let prefix = format!("{LINKS}/");
    let has_links = corpus.files().iter().any(|f| f.path().starts_with(&prefix));
    Ok(has_links.then(|| (pin.shown().to_string(), corpus)))
}

/// The gate over wz's `link.rs` `text` and the checkout, when there is one.
fn check_text(text: &str, checkout: Option<(&str, &Corpus)>, require: bool) -> Report {
    let mut report = Report::default();
    let mut findings = agreement_findings(text);
    match checkout {
        None if require => findings.push(
            "the ORACLE arm needs a checkout of the pinned zenoh and found none, and `--require` \
             was given. A skip must not report green (open debt 581 condition 3). Point \
             ZENOHD_SRC at one."
                .to_string(),
        ),
        None => report.out(SKIPPED),
        Some((shown_root, corpus)) => findings.extend(oracle_findings(text, corpus, shown_root)),
    }
    if !findings.is_empty() {
        report.out(format!(
            "upstream-link-axis: FAIL -- {} finding(s)",
            findings.len()
        ));
        for finding in &findings {
            report.out(format!("  {finding}"));
        }
        report.code = 1;
        return report;
    }
    let kinds = wz_kinds(text);
    let by_arm = kinds
        .iter()
        .filter(|k| kind(k).is_some_and(|mapped| mapped.3.is_some()))
        .count();
    let own = kinds
        .iter()
        .filter(|k| kind(k).is_some_and(|mapped| mapped.2.is_none()))
        .count();
    let place = match checkout {
        None => "code and table agree".to_string(),
        Some((shown_root, _)) => format!("graded against {shown_root}"),
    };
    report.out(format!(
        "  upstream-link-axis: wz's {} link kind(s), read off `pub enum LinkKind`, carry a \
         streamed / reliable answer each, {place}; {by_arm} graded per upstream `match` arm, \
         {own} of wz's own by the agreement arm alone",
        kinds.len()
    ));
    report
}

fn check(cx: &Context, require: bool) -> Report {
    let text = match cx.corpus().map(|c| c.file(WZ_LINK).map(|f| f.bytes())) {
        Ok(Some(Ok(bytes))) => universal_newlines(&decode_replace(bytes)),
        Ok(_) => return Report::refused(format!("upstream-link-axis: {WZ_LINK} cannot be read")),
        Err(e) => return Report::refused(format!("upstream-link-axis: {e}")),
    };
    match upstream_root(cx) {
        Ok(Some((shown_root, corpus))) => {
            check_text(&text, Some((shown_root.as_str(), corpus.as_ref())), require)
        }
        Ok(None) => check_text(&text, None, require),
        Err(e) => Report::refused(format!("upstream-link-axis: {e}")),
    }
}

// ---- The selftest ------------------------------------------------------------------------------

/// The doc table's rows, in the order they are written.
type Rows = Vec<(&'static str, (bool, bool))>;

fn truth() -> Rows {
    vec![
        ("tcp", (true, true)),
        ("udp", (false, false)),
        ("udp-reliable", (true, true)),
        ("tls", (true, true)),
        ("quic", (true, true)),
        ("quic-datagram", (false, false)),
        ("serial", (false, false)),
        ("unixpipe", (true, true)),
        ("unixsock-stream", (true, true)),
        ("vsock", (true, true)),
        ("ws", (false, true)),
        ("dtls", (false, false)),
    ]
}

/// `{**rows, link: value}`.
fn with(mut rows: Rows, link: &'static str, value: (bool, bool)) -> Rows {
    match rows.iter_mut().find(|(l, _)| *l == link) {
        Some(slot) => slot.1 = value,
        None => rows.push((link, value)),
    }
    rows
}

/// Each kind's two answers, as the rows of `facts` state them, in the order they are written.
type Answers = Vec<(&'static str, (bool, bool))>;

/// The kinds' true answers, by the rows of [`truth`].
fn true_answers() -> Answers {
    truth()
        .into_iter()
        .filter_map(|(row, value)| KINDS.iter().find(|k| k.1 == row).map(|k| (k.0, value)))
        .collect()
}

/// `answers` with `kind` answering `value`, added where it has no row.
fn answering(mut answers: Answers, kind: &'static str, value: (bool, bool)) -> Answers {
    match answers.iter_mut().find(|(k, _)| *k == kind) {
        Some(slot) => slot.1 = value,
        None => answers.push((kind, value)),
    }
    answers
}

/// `fn facts` with a row of `enum_name`'s variant for each of `answers`.
fn facts_of(enum_name: &str, answers: &Answers) -> String {
    let rows: String = answers
        .iter()
        .map(|(kind, (s, r))| {
            format!(
                "            {enum_name}::{kind} => KindFacts {{\n                scheme: \"x\",\n                \
                 streamed: {s},\n                reliable: {r},\n            }},\n"
            )
        })
        .collect();
    format!("    const fn facts(self) -> KindFacts {{\n        match self {{\n{rows}        }}\n    }}\n")
}

fn kind_names() -> Vec<&'static str> {
    KINDS.iter().map(|k| k.0).collect()
}

fn enum_of(kinds: &[&str]) -> String {
    let lines: String = kinds
        .iter()
        .map(|k| format!("    /// the {k} kind\n    {k},\n"))
        .collect();
    format!("pub enum LinkKind {{\n{lines}}}\n")
}

fn fixture(answers: &Answers, table: &str, kinds: Option<&[&str]>) -> String {
    let kinds: Vec<&str> = match kinds {
        Some(kinds) => kinds.to_vec(),
        None => kind_names(),
    };
    format!(
        "{}impl LinkKind {{\n{table}{}}}\n",
        enum_of(&kinds),
        facts_of("LinkKind", answers)
    )
}

fn table(rows: &Rows) -> String {
    let mut out = String::from("    /// | link | streamed | reliable |\n    /// |---|---|---|\n");
    for (link, (s, r)) in rows {
        out.push_str(&format!("    /// | {link} | {s} | {r} |\n"));
    }
    out
}

const UDP_MATCH: &str = concat!(
    "fn is_reliable(&self) -> bool {\n",
    "    match &self.variant {\n",
    "        V::Reliable(_) => true,\n",
    "        V::Connected(_) | V::Unconnected(_) => {\n",
    "            super::IS_RELIABLE\n",
    "        }\n",
    "    }\n",
    "}\n",
    "fn is_streamed(&self) -> bool {\n",
    "    match &self.variant {\n",
    "        V::Reliable(_) => true,\n",
    "        V::Connected(_) | V::Unconnected(_) => false,\n",
    "    }\n",
    "}\n",
);

/// A miniature `io/zenoh-links` answering the real values in the real shapes.
fn upstream_tree() -> BTreeMap<String, String> {
    let consts: [(&str, Option<&str>, &str); 10] = [
        ("tcp", Some("true"), "true"),
        ("udp", None, "false"),
        ("tls", Some("true"), "true"),
        ("quic", Some("true"), "true"),
        ("quic_datagram", Some("false"), "false"),
        ("serial", Some("false"), "false"),
        ("unixpipe", Some("true"), "true"),
        ("unixsock_stream", Some("true"), "true"),
        ("vsock", Some("true"), "true"),
        ("ws", Some("false"), "true"),
    ];
    let mut files = BTreeMap::new();
    for (name, s, r) in consts {
        let dir = format!("{LINKS}/zenoh-link-{name}/src");
        let body = match s {
            None => UDP_MATCH.to_string(),
            Some(s) => format!(
                "fn is_reliable(&self) -> bool {{\n    super::IS_RELIABLE\n}}\nfn is_streamed(&self) \
                 -> bool {{\n    {s}\n}}\n"
            ),
        };
        files.insert(format!("{dir}/unicast.rs"), body);
        files.insert(
            format!("{dir}/lib.rs"),
            format!("const IS_RELIABLE: bool = {r};\n"),
        );
    }
    files
}

const UPSTREAM: &str = "/fixture-upstream";

fn oracle(text: &str, files: BTreeMap<String, String>) -> Vec<String> {
    oracle_findings(text, &Corpus::in_memory(files), UPSTREAM)
}

/// Whether some finding holds `needle`; else the script's line for it, on `report`.
fn refused(report: &mut Report, label: &str, got: &[String], needle: &str) -> bool {
    if got.iter().any(|f| f.contains(needle)) {
        return true;
    }
    report.out(format!(
        "upstream-link-axis: SELFTEST FAIL -- `{label}` must be refused ({}); got {}",
        py_str(needle),
        py_str_list(got)
    ));
    false
}

fn selftest() -> Report {
    let mut report = Report::default();
    report.code = u8::from(!selftest_into(&mut report));
    report
}

/// The script's selftest, line for line; false at the first case that does not hold.
fn selftest_into(report: &mut Report) -> bool {
    let good = fixture(&true_answers(), &table(&truth()), None);
    let control = agreement_findings(&good);
    if !control.is_empty() {
        report.out(format!(
            "upstream-link-axis: SELFTEST FAIL -- the CONTROL must pass and it reported {}",
            py_str_list(&control)
        ));
        return false;
    }
    let mut grown = kind_names();
    grown.push("Carrier");
    let cases: [(&str, String, &str); 11] = [
        (
            "table-drift",
            fixture(
                &true_answers(),
                &table(&with(truth(), "ws", (true, true))),
                None,
            ),
            "doc table says",
        ),
        // A kind of wz's own has no upstream answer, so the table is all that holds its code.
        (
            "own-kind-table-drift",
            fixture(
                &true_answers(),
                &table(&with(truth(), "dtls", (true, true))),
                None,
            ),
            "doc table says",
        ),
        ("no-table", fixture(&true_answers(), "", None), "no `| link"),
        (
            "missing-row",
            fixture(
                &true_answers(),
                &table(&truth().into_iter().filter(|(l, _)| *l != "vsock").collect()),
                None,
            ),
            "does not list",
        ),
        (
            "unknown-variant",
            fixture(
                &answering(true_answers(), "Carrier", (true, true)),
                &table(&truth()),
                None,
            ),
            "does not declare",
        ),
        (
            "kind-without-a-row",
            fixture(
                &true_answers()
                    .into_iter()
                    .filter(|(k, _)| *k != "Vsock")
                    .collect(),
                &table(&truth()),
                None,
            ),
            "which `facts` has no row of",
        ),
        (
            "row-without-a-literal",
            fixture(&true_answers(), &table(&truth()), None).replacen(
                "streamed: true",
                "streamed: Self::STREAMED",
                1,
            ),
            "states no `streamed` literal",
        ),
        (
            "not-a-table",
            format!(
                "{}impl LinkKind {{\n    pub fn is_streamed(&self) -> bool {{ true }}\n    pub fn \
                 is_reliable(&self) -> bool {{ true }}\n}}\n",
                enum_of(&kind_names())
            ),
            "was not found as a table",
        ),
        (
            "names-another-enum",
            format!(
                "{}impl LinkKind {{\n{}{}}}\n",
                enum_of(&kind_names()),
                table(
                    &truth()
                        .into_iter()
                        .map(|(l, _)| (l, (true, true)))
                        .collect(),
                ),
                facts_of(
                    "InterceptorLink",
                    &true_answers()
                        .into_iter()
                        .map(|(k, _)| (k, (true, true)))
                        .collect(),
                )
            ),
            "names no `LinkKind` variant",
        ),
        (
            "enum-grew-past-the-mapping",
            fixture(
                &answering(true_answers(), "Carrier", (true, true)),
                &table(&with(truth(), "carrier", (true, true))),
                Some(grown.as_slice()),
            ),
            "which `KINDS` does not map",
        ),
        (
            "no-enum",
            fixture(&true_answers(), &table(&truth()), None)
                .replace("pub enum LinkKind", "enum Other"),
            "population is ZERO",
        ),
    ];
    for (name, body, needle) in &cases {
        if !refused(report, name, &agreement_findings(body), needle) {
            return false;
        }
    }
    let control = oracle(&good, upstream_tree());
    if !control.is_empty() {
        report.out(format!(
            "upstream-link-axis: SELFTEST FAIL -- the oracle CONTROL must pass and it reported {}",
            py_str_list(&control)
        ));
        return false;
    }
    let r2259 = fixture(
        &answering(
            answering(true_answers(), "Serial", (true, true)),
            "Ws",
            (true, true),
        ),
        &table(&with(
            with(truth(), "serial", (true, true)),
            "ws",
            (true, true),
        )),
        None,
    );
    let got = oracle(&r2259, upstream_tree());
    if !(refused(report, "r2259-ws", &got, "`ws`: wz says streamed")
        && refused(report, "r2259-serial", &got, "`serial`"))
    {
        return false;
    }
    let wrong_arm = fixture(
        &answering(true_answers(), "UdpReliable", (false, false)),
        &table(&with(truth(), "udp-reliable", (false, false))),
        None,
    );
    if !refused(
        report,
        "reliable-udp-graded-per-arm",
        &oracle(&wrong_arm, upstream_tree()),
        "udp::Reliable",
    ) {
        return false;
    }
    let wrong_datagram = fixture(
        &answering(true_answers(), "Udp", (true, true)),
        &table(&with(truth(), "udp", (true, true))),
        None,
    );
    let got = oracle(&wrong_datagram, upstream_tree());
    if !(refused(report, "udp-connected", &got, "udp::Connected")
        && refused(report, "udp-unconnected", &got, "udp::Unconnected"))
    {
        return false;
    }
    let mut undeclared = upstream_tree();
    undeclared.insert(
        format!("{LINKS}/zenoh-link-ws/src/unicast.rs"),
        "fn is_streamed(&self) -> bool {\n    match &self.v {\n        V::A(_) => false,\n    }\n}\n"
            .to_string(),
    );
    if !refused(
        report,
        "undeclared-match",
        &oracle(&good, undeclared),
        "names no arm",
    ) {
        return false;
    }
    let mut constant = upstream_tree();
    constant.insert(
        format!("{LINKS}/zenoh-link-udp/src/unicast.rs"),
        "fn is_streamed(&self) -> bool {\n    false\n}\n".to_string(),
    );
    if !refused(
        report,
        "arms-of-a-constant",
        &oracle(&good, constant),
        "answers with constants",
    ) {
        return false;
    }
    let mut uncovered = upstream_tree();
    uncovered.insert(
        format!("{LINKS}/zenoh-link-udp/src/unicast.rs"),
        UDP_MATCH.replace(
            "V::Reliable(_) => true,\n        V::Connected",
            "V::Reliable(_) => true,\n        V::Multicast(_) => false,\n        V::Connected",
        ),
    );
    if !refused(
        report,
        "uncovered-arm",
        &oracle(&good, uncovered),
        "no wz `LinkKind` stands for",
    ) {
        return false;
    }
    if !refused(
        report,
        "empty-upstream",
        &oracle(&good, BTreeMap::new()),
        "graded nothing",
    ) {
        return false;
    }
    report.out(
        "upstream-link-axis: selftest OK -- the agreement arm refuses a table that drifts from \
         the code (one of wz's own kinds too), a missing table, a missing row, a row naming a variant the enum lacks, a kind \
         with no row, a row with no literal answer, code that is no table of rows, rows naming \
         another enum, an enum grown past the mapping, and an unreadable enum; the oracle arm reproduces R2259's defect on both links, grades \
         each udp kind against its own upstream arm in both directions, refuses an undeclared \
         match, arms named on a constant, an upstream arm no kind stands for, and an empty \
         upstream tree -- past two clean controls, whose kinds include one of wz's own that no \
         upstream crate is read for",
    );
    true
}

/// The script's docstring, which its argparse prints as the description.
const DOC: Docstring = r#"R2260 (no register item) — WZ'S PER-PROTOCOL `is_streamed` / `is_reliable`
MUST BE UPSTREAM'S, BECAUSE THEY ARE UPSTREAM'S ACCESSORS.

## Why the citation says no item while the file answers for one

The debt this answers is open-debt item 593's residue, and 593 lives in the half
of the register that is not the store, so there is no `debt-` id to cite — the
same standing `feature_public_surface_census.py` is in for item 532, and the
convention's explicit declaration is the only true one. The item is named in
full here, which is what a reader grepping for it will find.

## What went wrong, which is the whole reason this exists

R2259 built `z_link_is_streamed` and `z_link_reliability` — zenoh-c accessors —
and derived their values from what WZ'S OWN framing does: "the two datagram
schemes are the unstreamed ones". It then wrote a doc comment asserting that
`Ws` was streamed "as upstream classifies it", citing a path.

Read at the pin, every part of that was wrong:

  * the PATH did not exist (`io/zenoh-link-ws/...`; upstream nests link crates
    one level deeper, under `io/zenoh-links/`);
  * upstream's ws link answers `is_streamed() == false`, the opposite;
  * so does `serial`;
  * and `ws` is the link where the two axes DISAGREE — unstreamed but reliable,
    a WebSocket's discrete BINARY messages over a retransmitting TCP connection.
    R2259 wrote the two as separate matches "so the coincidence does not look
    like a definition" and then filled them identically anyway.

None of that was reachable from wz's own sources. The value of these two
functions is not a wz design decision at all: they answer a zenoh-c accessor, so
upstream IS the specification and any derivation from wz's framing is a bug
wearing a rationale. This gate is what makes that checkable instead of stated.

## Two arms, and only one of them needs a checkout

  * The AGREEMENT arm reads the rows of wz's `LinkKind::facts` and wz's own doc TABLE
    and refuses any disagreement. It needs nothing but this tree, so it runs
    everywhere — including in the hook. It is NOT the oracle: R2259's table and
    R2259's code agreed with each other perfectly while both were wrong.
  * The ORACLE arm reads each upstream link crate's own `LinkUnicastTrait` impl
    and refuses any disagreement with wz. It needs a checkout at the pin, which
    is machine-local, so it SKIPS when there is none -- and a skip must not
    report green, so `--require` turns that skip into a FAIL and the lane that
    has a checkout passes it.

## R2810 — the population is the ENUM, and a `match` is graded per arm

Until R2810 the set of kinds this gate graded was a dict written in this file,
ten entries long. R2810 added an eleventh kind to `LinkKind`, and the gate went
on printing "wz's 10 link kind(s) ... graded" and passing: the new kind named no
variant in either `!matches!` body (it is streamed AND reliable), so nothing the
gate read mentioned it, and a hand-written population cannot notice what it was
never told. The population is now READ off `pub enum LinkKind`, and the mapping
below must cover it exactly — an enum variant the mapping does not name is a
finding, as is a mapping entry the enum does not have, and an enum that cannot
be read (population zero) is a finding rather than a clean grade.

The same round retired the `CONDITIONAL` escape. Upstream's udp link answers
both accessors with a `match` on its variant, and this gate used to DECLARE it
conditional and stop grading it, on the ground that "wz has no reliable-UDP
link". wz now has one, so the declaration had become a way to leave a link
ungraded. Instead each wz kind names the upstream ARM(S) it stands for, and the
oracle reads the arms out of upstream's `match` and grades each kind against
its own: `Udp` against `Connected` and `Unconnected`, `UdpReliable` against
`Reliable`. Held in every direction: a kind mapped to arms of a link that
answers with a constant is a finding, a link that answers with a `match` while
its kind names no arm is a finding, and an upstream arm no wz kind stands for
is a finding — that last one is the parity statement the old declaration was
quietly waiving.

Upstream's `is_reliable` for most links is `super::IS_RELIABLE`, the crate's
constant; for udp's two datagram arms it is that constant too, inside the
`match`. So the oracle resolves the constant wherever it appears rather than
reading it in place of the function, which is what the pre-R2810 reader did —
and for udp that constant is the answer of two arms out of three.
"#;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree"),
    Arg::flag(&["--require"], "require")
        .help("the oracle arm must run; a missing checkout FAILs instead of skipping"),
    Arg::flag(&["--selftest"], "selftest").help("drive the verdicts"),
])
.description(DOC);

/// The gate.
pub struct UpstreamLinkAxis;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UpstreamLinkAxis;

impl Gate for UpstreamLinkAxis {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/upstream_link_axis_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn cli(&self) -> Cli {
        CLI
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
        if args.flag("check") {
            return check(cx, args.flag("require"));
        }
        Report {
            stdout: format!("{}\n", CLI.usage(prog)),
            stderr: String::new(),
            code: 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "upstream_link_axis_gate");
    }

    #[test]
    fn upstream_link_axis_gate_selftest_holds_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .starts_with("upstream-link-axis: selftest OK -- the agreement arm refuses"));
        assert_eq!(report.stdout.lines().count(), 1);
    }

    #[test]
    fn upstream_link_axis_gate_reads_the_enum_without_its_prose() {
        let text =
            "pub enum LinkKind {\n    /// names Tcp, in prose\n    #[default]\n    Tcp,\n    \
                    // Udp,\n    Ws,\n}\n";
        assert_eq!(wz_kinds(text), ["Tcp", "Ws"]);
        assert!(wz_kinds("enum Other {\n    Tcp,\n}\n").is_empty());
    }

    #[test]
    fn upstream_link_axis_gate_reads_an_answer_as_a_constant_or_by_arm() {
        assert_eq!(
            answer(Some("\n    super::IS_RELIABLE\n"), Some(true)),
            Some(Answer::Const(true))
        );
        assert_eq!(
            answer(Some(" { false } "), None),
            Some(Answer::Const(false))
        );
        assert_eq!(answer(Some("{ false },"), None), None);
        assert_eq!(answer(Some("IS_RELIABLE"), None), None);
        let arms = answer(
            Some(&fn_body(UDP_MATCH, "is_reliable").unwrap()),
            Some(false),
        );
        assert_eq!(
            arms,
            Some(Answer::Arms(vec![
                ("Reliable".to_string(), true),
                ("Connected".to_string(), false),
                ("Unconnected".to_string(), false),
            ]))
        );
        assert_eq!(
            shown(arms.as_ref()),
            "{'Reliable': True, 'Connected': False, 'Unconnected': False}"
        );
        assert_eq!(
            fn_body("fn is_streamed(&self) -> bool { {", "is_streamed"),
            None
        );
    }

    #[test]
    fn upstream_link_axis_gate_skips_or_requires_the_oracle_arm() {
        let good = fixture(&true_answers(), &table(&truth()), None);
        let skipped = check_text(&good, None, false);
        assert_eq!(skipped.code, 0);
        assert_eq!(
            skipped.stdout,
            format!(
                "{SKIPPED}\n  upstream-link-axis: wz's 12 link kind(s), read off `pub enum \
                 LinkKind`, carry a streamed / reliable answer each, code and table agree; 2 \
                 graded per upstream `match` arm, 1 of wz's own by the agreement arm alone\n"
            )
        );
        let required = check_text(&good, None, true);
        assert_eq!(required.code, 1);
        assert!(required
            .stdout
            .starts_with("upstream-link-axis: FAIL -- 1 finding(s)\n  the ORACLE arm needs"));
        let corpus = Corpus::in_memory(upstream_tree());
        let graded = check_text(&good, Some(("/up", &corpus)), true);
        assert_eq!(graded.code, 0, "{}", graded.stdout);
        assert!(graded.stdout.contains("each, graded against /up; 2 graded"));
    }

    #[test]
    fn upstream_link_axis_gate_prints_its_usage_without_a_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "usage: upstream_link_axis_gate.py [-h] [--check] [--require] [--selftest]\n"
        );
        assert!(report.stderr.is_empty());
    }
}
