// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `released-port`: a socket's number never outlives the socket while something dials it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! released_port_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. The population is every
//! `.local_addr()` in a `.rs` file under `crates/`, read after comments are blanked and literal
//! bodies blanked (`SourceFile::stripped`), keyed by the path a merged test file had
//! (`pylib::test_sources::canonical`).
//!
//! # The rule
//!
//! A socket's number never outlives the socket while something dials it: a test that needs an
//! address nobody answers on holds a socket bound and never listening (`refusing_port`), because a
//! number let go is handed to the next `bind(:0)`, including a listener beside it in the same
//! binary. The population is every `.local_addr()` in a `.rs` file under `crates/`, with comments
//! and literal bodies blanked, each classed in a closed set of shapes; a number read from a socket
//! that is then dropped while something dials it is a finding.
//!
//! # Differences from the script
//! 1. The comments are blanked by rustc's lexer, where the script removes them with
//!    `rust_comments.strip_comments` (`wz_corpus::strip` lists how the two differ): a receiver
//!    written across a comment keeps that comment's width as spaces here.
//! 2. The files are the corpus's `.rs` files under `crates/`, tracked and untracked but not
//!    ignored, where the script lists the tracked ones (`git ls-files -- crates`).
//! 3. Offsets are byte offsets; a check the script makes on one character reads the whole
//!    character here, so the two agree on every text.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{strip, Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;
use crate::text::{py_str_list, py_tuple};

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

const CLASSES: [&str; 4] = [
    "listen-picker",
    "not-a-port",
    "bind-probe",
    "held-elsewhere",
];

/// `file::fn::socket` -> (class, reason), in the script's order.
const CLASSIFIED: &[(&str, &str, &str)] = &[
    (
        "crates/wz-host-test-support/src/lib.rs::old_shape::<temp>",
        "bind-probe",
        "the old bind-read-drop shape reproduced ON PURPOSE, to count how often \
         this host re-hands a released number; the number is only compared, \
         never dialled",
    ),
    (
        "crates/wz-runtime-tokio/tests/datagram_rx_pool_allocations.rs::link::listener",
        "held-elsewhere",
        "the listener is moved into `Reader::Accept { _listener }`, and that \
         reader leaves the arm inside the same `Link` as the number, so the \
         demux socket stays bound for as long as datagrams are sent to it",
    ),
    (
        "crates/wz-runtime-tokio/src/link_pipeline.rs::tcp_pair::listener",
        "held-elsewhere",
        "the number is dialled once, while the listener holds it, and what leaves the \
         helper is the connected pair; the accepted stream it returns keeps the \
         listener's local address, so the number stays bound for as long as the test \
         holds the pair, and nothing dials it again",
    ),
    (
        "crates/wz-runtime-tokio/src/udp_pipeline.rs::\
         udp_demux_counts_a_source_it_refuses_once_the_listener_is_gone::demux",
        "held-elsewhere",
        "dropping the listener handle is the subject; the UDP socket lives on in the \
         demux pump the accepted face's inputs (`wire_inputs`) still hold by Arc, \
         which is where the stray datagrams to this number must arrive and be refused",
    ),
    (
        "crates/wz-capi-coop/src/scout_answer.rs::bind::replies",
        "not-a-port",
        "the pair is each reply socket and the interface address it was bound on, both \
         kept in the answerer the function returns; no number is read off a socket, and \
         the reply sockets live as long as the answerer does",
    ),
];

static LOCAL_ADDR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.\s*local_addr\s*\(\s*\)", pyre::NONE));
static BIND_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:\bbind\w*|::bind)\s*(?:::<[^>]*>)?\s*\(", pyre::NONE));
static FN_DECL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z_]\w*)", pyre::NONE));
static IDENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_]\w*\Z", pyre::NONE));
static LET_TUPLE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blet\s+\(([^()=;]*)\)\s*(?::[^=;]*)?=", pyre::NONE));
static CARRIER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*let\s+(?:mut\s+)?([A-Za-z_]\w*)\b", pyre::NONE));
static PATTERN_PREFIX: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:ref\s+)?(?:mut\s+)?", pyre::NONE));
static MOVE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bmove\b", pyre::NONE));
static RETURN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\breturn\b", pyre::NONE));

/// A block or a fn body: the offsets of its `{` and its `}`.
type Span = (usize, usize);
/// A fn with a body: its name and its body's span.
type FnBody = (String, usize, usize);
/// A member: its key, its line and its shape.
pub type Site = (String, usize, String);

/// `s[a:b]` as Python slices it: empty when `a >= b`, cut at the end.
fn sl(s: &str, a: usize, b: usize) -> &str {
    let b = b.min(s.len());
    if a >= b {
        ""
    } else {
        &s[a..b]
    }
}

/// Every brace pair over literal-blanked text, in the order the closes are met.
fn braces(text: &str) -> Vec<Span> {
    let mut pairs = Vec::new();
    let mut stack = Vec::new();
    for (i, b) in text.bytes().enumerate() {
        if b == b'{' {
            stack.push(i);
        } else if b == b'}' {
            if let Some(open) = stack.pop() {
                pairs.push((open, i));
            }
        }
    }
    pairs
}

fn close_of(pairs: &[Span], open: usize) -> Option<usize> {
    pairs.iter().find(|(o, _)| *o == open).map(|(_, c)| *c)
}

/// `(name, open, close)` for every fn with a body.
fn fn_bodies(text: &str, pairs: &[Span]) -> Vec<FnBody> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for m in FN_DECL.finditer(text) {
        let mut j = m.end();
        while j < bytes.len() && bytes[j] != b'{' && bytes[j] != b';' {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'{' {
            if let Some(close) = close_of(pairs, j) {
                out.push((m.g(1).to_string(), j, close));
            }
        }
    }
    out
}

fn innermost(spans: &[Span], pos: usize) -> Option<Span> {
    let mut best: Option<Span> = None;
    for &(o, c) in spans {
        if o < pos && pos < c && best.is_none_or(|b| o > b.0) {
            best = Some((o, c));
        }
    }
    best
}

/// The expression `.local_addr()` is called on, read backwards from `dot`.
fn receiver(text: &str, dot: usize) -> &str {
    let mut i = dot;
    let mut depth = 0;
    while i > 0 {
        let ch = text[..i].chars().next_back().expect("a character before i");
        let step = ch.len_utf8();
        if depth > 0 {
            if ch == ')' || ch == ']' {
                depth += 1;
            } else if ch == '(' || ch == '[' {
                depth -= 1;
            }
            i -= step;
            continue;
        }
        if ch == ')' || ch == ']' {
            depth += 1;
            i -= step;
            continue;
        }
        if py::is_alnum(ch) || "_.?:".contains(ch) || py::is_space(ch) {
            i -= step;
            continue;
        }
        if ch == '!' || ch == '&' {
            i -= step;
            continue;
        }
        break;
    }
    py::strip(&text[i..dot])
}

/// Positions of `;` directly inside the block `(lo, hi)`, not nested.
fn top_level_semis(text: &str, lo: usize, hi: usize) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth: i64 = 0;
    for (i, &b) in bytes.iter().enumerate().take(hi).skip(lo + 1) {
        match b {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => depth -= 1,
            b';' if depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

fn statement_start(text: &str, block: Span, pos: usize) -> usize {
    top_level_semis(text, block.0, block.1)
        .into_iter()
        .rev()
        .find(|s| *s < pos)
        .map_or(block.0 + 1, |s| s + 1)
}

/// The name a `let` binds the statement containing `pos` to.
fn carrier(text: &str, block: Span, pos: usize) -> Option<String> {
    let start = statement_start(text, block, pos);
    CARRIER
        .match_(sl(text, start, pos))
        .map(|m| m.g(1).to_string())
}

/// Whether `name` is used in `lit`, format-string captures included.
fn mentions(lit: &str, name: &str) -> bool {
    Re::new(&format!(r"\b{}\b", pyre::escape(name)), pyre::NONE)
        .search(lit)
        .is_some()
}

/// Whether `block` is the body of a fn that returns nothing.
fn unit_fn_body(text: &str, block: Span, fns: &[FnBody]) -> bool {
    for (_, o, c) in fns {
        if (*o, *c) == block {
            let from = text[..*o].rfind("fn").unwrap_or(0);
            return !text[from..*o].contains("->");
        }
    }
    false
}

/// A character `\w` matches.
fn is_word(c: char) -> bool {
    py::is_alnum(c) || c == '_'
}

/// Whether `before` (stripped on the right) ends with `&\s*mut`.
fn ends_with_mut_borrow(before: &str) -> bool {
    before
        .strip_suffix("mut")
        .is_some_and(|rest| py::rstrip(rest).ends_with('&'))
}

/// Whether `before` (stripped on the right) ends with `\bdrop\s*\(\s*`.
fn ends_with_drop_call(before: &str) -> bool {
    before.strip_suffix('(').is_some_and(|rest| {
        py::rstrip(rest)
            .strip_suffix("drop")
            .is_some_and(|head| !head.chars().next_back().is_some_and(is_word))
    })
}

/// Whether `before` ends with `\blet\s+(?:mut\s+)?`: it needs whitespace at its end, so
/// text stripped on the right never does, as in the script.
fn ends_with_let(before: &str) -> bool {
    let trimmed = py::rstrip(before);
    if trimmed.len() == before.len() {
        return false;
    }
    let head = trimmed
        .strip_suffix("mut")
        .filter(|h| py::rstrip(h).len() < h.len())
        .map_or(trimmed, py::rstrip);
    head.strip_suffix("let")
        .is_some_and(|h| !h.chars().next_back().is_some_and(is_word))
}

fn braces_close(text: &str, opened: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    for (i, b) in text.bytes().enumerate().skip(opened) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The body of the closure or async block whose `move` ends at `at`: between its braces, or, of a
/// closure whose body is an expression, up to the bracket or comma that ends the expression.
fn moved_body(text: &str, at: usize) -> Option<Span> {
    let skip = |from: usize| text.len() - py::lstrip(&text[from..]).len();
    let params = skip(at);
    if text[params..].starts_with('|') {
        let body = skip(params + 1 + text[params + 1..].find('|')? + 1);
        if !text[body..].starts_with(['{', '-']) {
            let mut depth: i64 = 0;
            for (i, b) in text.bytes().enumerate().skip(body) {
                match b {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
                if depth < 0 || (depth == 0 && matches!(b, b',' | b';')) {
                    return Some((body, i));
                }
            }
            return None;
        }
    }
    let opened = at + text[at..].find('{')?;
    Some((opened, braces_close(text, opened)?))
}

/// Whether the socket named `sock` is still owned by something after `pos`.
fn held(text: &str, lit: &str, block: Span, pos: usize, sock: &str) -> bool {
    let word = Re::new(&format!(r"\b{}\b", pyre::escape(sock)), pyre::NONE);
    for m in word.finditer(sl(lit, pos, block.1)) {
        let at = pos + m.start();
        let inner = sl(text, block.0 + 1, at);
        if inner.matches('{').count() != inner.matches('}').count() {
            continue;
        }
        let after = py::lstrip(sl(text, at + sock.len(), text.len()));
        let before = py::rstrip(&text[..at]);
        if after.starts_with('.') {
            continue;
        }
        if before.ends_with('&') || ends_with_mut_borrow(before) {
            continue;
        }
        if ends_with_drop_call(before) {
            continue;
        }
        if ends_with_let(before) {
            continue;
        }
        return true;
    }
    for m in MOVE.finditer(sl(text, pos, block.1)) {
        let at = pos + m.end();
        if let Some((opened, close)) = moved_body(text, at) {
            if opened < block.1 && word.search(sl(lit, opened, close)).is_some() {
                return true;
            }
        }
    }
    false
}

/// Whether the value at `pos` (or carried by `name`) leaves `block`.
fn escapes(
    text: &str,
    lit: &str,
    block: Span,
    pos: usize,
    name: Option<&str>,
    fns: &[FnBody],
) -> bool {
    if unit_fn_body(text, block, fns) {
        return false;
    }
    let tail_start = top_level_semis(text, block.0, block.1)
        .last()
        .map_or(block.0 + 1, |s| s + 1);
    if pos >= tail_start && !py::strip(sl(text, tail_start, block.1)).is_empty() {
        return true;
    }
    if let Some(name) = name {
        if mentions(sl(lit, tail_start, block.1), name) {
            return true;
        }
    }
    let bytes = text.as_bytes();
    for m in RETURN.finditer(sl(text, pos, block.1)) {
        let at = pos + m.end();
        let end = (at..block.1)
            .find(|&j| bytes[j] == b';' || bytes[j] == b'}')
            .unwrap_or(block.1);
        if let Some(name) = name {
            if mentions(sl(lit, at, end), name) {
                return true;
            }
        }
    }
    false
}

/// Whether the socket itself leaves the block beside its number.
fn moved_out(text: &str, lit: &str, block: Span, recv: &str) -> bool {
    let tail_start = top_level_semis(text, block.0, block.1)
        .last()
        .map_or(block.0 + 1, |s| s + 1);
    Re::new(&format!(r"\b{}\b(?!\s*\.)", pyre::escape(recv)), pyre::NONE)
        .search(sl(lit, tail_start, block.1))
        .is_some()
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// `(key, line, shape)` for every member in one file: `text` has literal bodies blanked,
/// `lit` keeps them; both have the same length.
fn sites_of(rel: &str, text: &str, lit: &str) -> Vec<Site> {
    assert_eq!(lit.len(), text.len(), "blanking must preserve offsets");
    let pairs = braces(text);
    let fns = fn_bodies(text, &pairs);
    let fn_spans: Vec<Span> = fns.iter().map(|(_, o, c)| (*o, *c)).collect();
    let mut out = Vec::new();
    for m in LOCAL_ADDR.finditer(text) {
        let dot = m.start();
        let line = line_of(text, dot);
        let owner = innermost(&fn_spans, dot);
        let fn_name = fns
            .iter()
            .find(|(_, o, c)| Some((*o, *c)) == owner)
            .map_or("<top>", |(n, _, _)| n.as_str());
        let recv = receiver(text, dot);
        if BIND_CALL.search(recv).is_some() {
            out.push((format!("{rel}::{fn_name}::<temp>"), line, "T".to_string()));
            continue;
        }
        let Some(owner) = owner else {
            continue;
        };
        if IDENT.match_(recv).is_none() {
            continue;
        }
        let lets = Re::new(
            &format!(r"\blet\s+(?:mut\s+)?{}\b[^=;]*=", pyre::escape(recv)),
            pyre::NONE,
        );
        let Some(last) = lets
            .finditer(sl(text, owner.0, dot))
            .last()
            .map(|l| l.start())
        else {
            continue;
        };
        let let_at = owner.0 + last;
        let Some(scope) = innermost(&pairs, let_at) else {
            continue;
        };
        let init_end = top_level_semis(text, scope.0, scope.1)
            .into_iter()
            .find(|s| *s > let_at)
            .unwrap_or(scope.1);
        if BIND_CALL.search(sl(text, let_at, init_end)).is_none() {
            continue;
        }
        let name = carrier(text, scope, dot);
        let drop_re = Re::new(
            &format!(r"\bdrop\s*\(\s*{}\s*\)", pyre::escape(recv)),
            pyre::NONE,
        );
        if let Some(dropped) = drop_re.search(sl(text, dot, owner.1)) {
            let after = dot + dropped.end();
            if name
                .as_deref()
                .is_none_or(|name| mentions(sl(lit, after, owner.1), name))
            {
                out.push((format!("{rel}::{fn_name}::{recv}"), line, "D".to_string()));
                continue;
            }
        }
        if escapes(text, lit, scope, dot, name.as_deref(), &fns)
            && !moved_out(text, lit, scope, recv)
            && !held(text, lit, scope, dot + 1, recv)
        {
            out.push((format!("{rel}::{fn_name}::{recv}"), line, "S".to_string()));
        }
    }
    out.extend(pair_sites(rel, text, lit, &pairs, &fns));
    out
}

/// The same three releases when a helper hands back `(socket, address)` and the caller
/// destructures it.
fn pair_sites(rel: &str, text: &str, lit: &str, pairs: &[Span], fns: &[FnBody]) -> Vec<Site> {
    let fn_spans: Vec<Span> = fns.iter().map(|(_, o, c)| (*o, *c)).collect();
    let mut out = Vec::new();
    for m in LET_TUPLE.finditer(text) {
        let let_at = m.start();
        let Some(owner) = innermost(&fn_spans, let_at) else {
            continue;
        };
        let fn_name = fns
            .iter()
            .find(|(_, o, c)| (*o, *c) == owner)
            .map(|(n, _, _)| n.as_str())
            .expect("the owner is a fn");
        let Some(scope) = innermost(pairs, let_at) else {
            continue;
        };
        let init_end = top_level_semis(text, scope.0, scope.1)
            .into_iter()
            .find(|s| *s > let_at)
            .unwrap_or(scope.1);
        if BIND_CALL.search(sl(text, m.end(), init_end)).is_none() {
            continue;
        }
        let names: Vec<String> = m
            .g(1)
            .split(',')
            .map(|part| py::strip(&PATTERN_PREFIX.sub_str(part, "")).to_string())
            .filter(|part| !part.is_empty())
            .collect();
        if names.is_empty() || !names.iter().all(|p| p == "_" || IDENT.match_(p).is_some()) {
            continue;
        }
        let line = line_of(text, let_at);
        let named: Vec<&String> = names.iter().filter(|p| *p != "_").collect();
        if names.iter().any(|p| p == "_") && !named.is_empty() {
            out.push((format!("{rel}::{fn_name}::_"), line, "T".to_string()));
            continue;
        }
        for sock in &named {
            let others: Vec<&&String> = named.iter().filter(|p| *p != sock).collect();
            if others.is_empty() {
                continue;
            }
            let drop_re = Re::new(
                &format!(r"\bdrop\s*\(\s*{}\s*\)", pyre::escape(sock)),
                pyre::NONE,
            );
            if let Some(dropped) = drop_re.search(sl(text, init_end, owner.1)) {
                let after = init_end + dropped.end();
                if others.iter().any(|o| mentions(sl(lit, after, owner.1), o)) {
                    out.push((format!("{rel}::{fn_name}::{sock}"), line, "D".to_string()));
                    break;
                }
                continue;
            }
            if !held(text, lit, scope, init_end, sock)
                && others
                    .iter()
                    .any(|o| escapes(text, lit, scope, init_end, Some(o.as_str()), fns))
            {
                out.push((format!("{rel}::{fn_name}::{sock}"), line, "S".to_string()));
                break;
            }
        }
    }
    out
}

/// The members of one file's source, stripped here.
fn sites(rel: &str, raw: &str) -> Vec<Site> {
    sites_of(
        rel,
        &strip(raw, Literals::Blank),
        &strip(raw, Literals::Keep),
    )
}

/// Every member of the tree, the files in the order of their paths.
fn population(corpus: &Corpus) -> Result<Vec<Site>, String> {
    let mut files: Vec<&wz_corpus::SourceFile> = corpus
        .files_in(&["crates/**/*.rs"])
        .filter(|f| f.path().starts_with("crates/") && f.path().ends_with(".rs"))
        .collect();
    files.sort_by(|a, b| a.path().cmp(b.path()));
    let mut out = Vec::new();
    for file in files {
        let raw = file.text().map_err(|e| e.to_string())?;
        if !raw.contains("local_addr") {
            continue;
        }
        let text = file.stripped(Literals::Blank).map_err(|e| e.to_string())?;
        let lit = file.stripped(Literals::Keep).map_err(|e| e.to_string())?;
        out.extend(sites_of(&test_sources::canonical(file.path()), text, lit));
    }
    Ok(out)
}

/// The findings over `members` against the classification.
fn judge(members: &[Site], classified: &[(&str, &str, &str)]) -> Vec<String> {
    let mut findings = Vec::new();
    if members.is_empty() {
        findings.push(
            "the derivation found no site at all, which reads exactly like a clean \
             tree and is not evidence of one"
                .to_string(),
        );
    }
    let keys: BTreeSet<&str> = members.iter().map(|(k, _, _)| k.as_str()).collect();
    for (key, line, shape) in members {
        if !classified.iter().any(|(k, _, _)| k == key) {
            let mut parts = key.split("::");
            let path = parts.next().unwrap_or("");
            let fn_name = parts.next().unwrap_or("");
            findings.push(format!(
                "{path}:{line}: a released port (shape {shape}) in \
                 `{fn_name}`, unclassified. If the number is dialled and \
                 must refuse, HOLD it: `wz_host_test_support::refusing_port`. \
                 Otherwise classify it ({}) with its reason.",
                CLASSES.join(", ")
            ));
        }
    }
    for (key, class, reason) in classified {
        if !CLASSES.contains(class) {
            findings.push(format!(
                "{key}: class `{class}` is not one of {}",
                py_tuple(&CLASSES)
            ));
        }
        if py::strip(reason).is_empty() {
            findings.push(format!("{key}: classified with no reason"));
        }
        if !keys.contains(key) {
            findings.push(format!(
                "{key}: classified, but no such released-port site exists"
            ));
        }
    }
    findings
}

/// The selftest's fixtures: name, source, the members wanted.
const FIXTURES: &[(&str, &str, usize)] = &[
    (
        "T",
        "fn free() -> u16 {\n    std::net::TcpListener::bind(\"127.0.0.1:0\").unwrap().local_addr().unwrap().port()\n}\n",
        1,
    ),
    (
        "D",
        "async fn t() {\n    let doomed = TcpListener::bind(\"127.0.0.1:0\").await.unwrap();\n    let addr = doomed.local_addr().unwrap();\n    drop(doomed);\n    dial(format!(\"tcp/{addr}\"));\n}\n",
        1,
    ),
    (
        "S-block",
        "fn t() {\n    let dead = {\n        let l = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n        l.local_addr().unwrap()\n    };\n    dial(dead);\n}\n",
        1,
    ),
    (
        "S-return",
        "fn pick() -> u16 {\n    let l = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let port = l.local_addr().unwrap().port();\n    if port == 0 { panic!() }\n    return port;\n}\n",
        1,
    ),
    (
        "held",
        "async fn t() {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").await.unwrap();\n    let addr = listener.local_addr().unwrap();\n    let (s, _) = listener.accept().await.unwrap();\n    drop(s);\n}\n",
        0,
    ),
    (
        "moved-out",
        "fn pair() -> (TcpListener, SocketAddr) {\n    let l = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let a = l.local_addr().unwrap();\n    (l, a)\n}\n",
        0,
    ),
    (
        "dropped-after-use",
        "async fn t() {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").await.unwrap();\n    let addr = listener.local_addr().unwrap();\n    serve(&listener, addr).await;\n    drop(listener);\n}\n",
        0,
    ),
    (
        "not-bound",
        "async fn t(stream: TcpStream) {\n    let s = connect().await;\n    let a = s.local_addr().unwrap();\n    drop(s);\n    log(a);\n}\n",
        0,
    ),
    (
        "pair D",
        "async fn t() {\n    let sut = {\n        let (probe, addr) = bind_loopback().await;\n        drop(probe);\n        addr\n    };\n    listen(format!(\"tcp/{sut}\"));\n}\n",
        1,
    ),
    (
        "pair S",
        "fn dead() -> SocketAddr {\n    let (l, a) = bind_loopback();\n    a\n}\n",
        1,
    ),
    (
        "pair wildcard",
        "async fn t() {\n    let (_, addr) = bind_loopback().await;\n    dial(addr);\n}\n",
        1,
    ),
    (
        "move closure whose body is one expression",
        "fn relay() -> String {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let at = listener.local_addr().unwrap();\n    std::thread::spawn(move || serve(&listener));\n    format!(\"tcp/{at}\")\n}\n",
        0,
    ),
    (
        "a socket named after the one expression of a move closure",
        "fn relay() -> SocketAddr {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let at = listener.local_addr().unwrap();\n    std::thread::spawn(move || serve());\n    look(&listener);\n    at\n}\n",
        1,
    ),
    (
        "move closure",
        "fn proxy() -> u16 {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let port = listener.local_addr().unwrap().port();\n    std::thread::spawn(move || { let _ = listener.accept(); });\n    port\n}\n",
        0,
    ),
    (
        "async move task",
        "async fn fixture() -> SocketAddr {\n    let listener = TcpListener::bind(\"127.0.0.1:0\").await.unwrap();\n    let addr = listener.local_addr().unwrap();\n    tokio::spawn(async move { serve_on(listener).await });\n    addr\n}\n",
        0,
    ),
    (
        "held on one branch only",
        "fn free_port() -> u16 {\n    let mut rejected = Vec::new();\n    loop {\n        let listener = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n        let port = listener.local_addr().unwrap().port();\n        if seen(port) {\n            rejected.push(listener);\n            continue;\n        }\n        return port;\n    }\n}\n",
        1,
    ),
    (
        "unit fn tail",
        "async fn t() {\n    let bound = bind_endpoint(\"udp/127.0.0.1:0\").await.unwrap();\n    let addr = bound.local_addr().unwrap();\n    run(&bound).await;\n    assert_eq!(seen(), addr)\n}\n",
        0,
    ),
    (
        "pair held",
        "async fn t() {\n    let (listener, addr) = bind_loopback().await;\n    tokio::spawn(serve(listener));\n    dial(addr);\n}\n",
        0,
    ),
    (
        "brace in a literal",
        "fn t() {\n    let l = TcpListener::bind(\"127.0.0.1:0\").unwrap();\n    let a = format!(\"{}}}\", l.local_addr().unwrap());\n    drop(l);\n    dial(a);\n}\n",
        1,
    ),
];

/// The selftest's failures, in its order.
fn selftest_failures() -> Vec<String> {
    let mut bad = Vec::new();
    for (name, src, want) in FIXTURES {
        let got = sites("x.rs", src).len();
        if got != *want {
            bad.push(format!("{name}: {got} site(s), want {want}"));
        }
    }
    let member = [("x.rs::t::doomed".to_string(), 3, "D".to_string())];
    let row = ("x.rs::t::doomed", "listen-picker", "a child listens on it");
    let verdicts: [(&str, Vec<String>, usize); 6] = [
        ("unclassified member", judge(&member, &[]), 1),
        ("classified member", judge(&member, &[row]), 0),
        (
            "row naming no member",
            judge(
                &member,
                &[
                    row,
                    ("x.rs::gone::l", "listen-picker", "a child listens on it"),
                ],
            ),
            1,
        ),
        (
            "class outside the set",
            judge(&member, &[("x.rs::t::doomed", "dial-target", "r")]),
            1,
        ),
        (
            "row with no reason",
            judge(&member, &[("x.rs::t::doomed", "bind-probe", " ")]),
            1,
        ),
        ("empty population", judge(&[], &[]), 1),
    ];
    for (name, found, want) in verdicts {
        if found.len() != want {
            bad.push(format!(
                "verdict, {name}: {} finding(s), want {want}",
                found.len()
            ));
        }
    }
    bad
}

/// The gate.
pub struct ReleasedPort;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ReleasedPort;

impl Gate for ReleasedPort {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify released_port_gate")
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

    /// `--selftest` alone, nothing, or a refusal of anything else.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        if !argv.is_empty() {
            let mut report = Report {
                code: 2,
                ..Report::default()
            };
            report.err(format!(
                "released-port gate: unknown argument(s) {}",
                py_str_list(argv)
            ));
            return report;
        }
        self.check(cx)
    }

    fn check(&self, cx: &Context) -> Report {
        let members = match cx.corpus().map_err(|e| e.to_string()).and_then(population) {
            Ok(members) => members,
            Err(message) => return Report::refused(format!("released-port gate: {message}")),
        };
        let count = |shape: &str| members.iter().filter(|(_, _, s)| s == shape).count();
        let mut report = Report::default();
        report.out(format!(
            "released-port gate: {} site(s) where a socket's number \
             outlives the socket (T {}, D {}, S {}); {} classified",
            members.len(),
            count("T"),
            count("D"),
            count("S"),
            CLASSIFIED.len()
        ));
        let findings = judge(&members, CLASSIFIED);
        for finding in &findings {
            report.out(format!("  FAIL {finding}"));
        }
        if !findings.is_empty() {
            report.out(format!(
                "released-port gate: FAIL -- {} finding(s)",
                findings.len()
            ));
            report.code = 1;
            return report;
        }
        report.out("released-port gate: ok");
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let bad = selftest_failures();
        let mut report = Report::default();
        for line in &bad {
            report.out(format!("  released-port selftest FAIL -- {line}"));
        }
        if !bad.is_empty() {
            report.code = 1;
            return report;
        }
        report.out(format!(
            "released-port gate: selftest ok ({} fixture(s), controls included)",
            FIXTURES.len()
        ));
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ends_with_drop_call, ends_with_let, ends_with_mut_borrow, judge, population, receiver,
        selftest_failures, sites, CLASSIFIED, FIXTURES,
    };
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "released_port_gate");
    }

    #[test]
    fn released_port_reads_every_fixture_shape_and_control() {
        for (name, src, want) in FIXTURES {
            assert_eq!(sites("x.rs", src).len(), *want, "{name}");
        }
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn released_port_keys_a_site_by_file_fn_and_socket() {
        let (_, src, _) = FIXTURES[1];
        assert_eq!(
            sites("x.rs", src),
            [("x.rs::t::doomed".to_string(), 3, "D".to_string())]
        );
        let (_, src, _) = FIXTURES[0];
        assert_eq!(
            sites("x.rs", src),
            [("x.rs::free::<temp>".to_string(), 2, "T".to_string())]
        );
    }

    #[test]
    fn released_port_reads_the_receiver_backwards() {
        let text = "let a = (x.y)[0].z.local_addr()";
        assert_eq!(receiver(text, text.find(".local").unwrap()), "(x.y)[0].z");
        let text = "f(&listener.local_addr()";
        assert_eq!(receiver(text, text.find(".local").unwrap()), "&listener");
    }

    #[test]
    fn released_port_reads_a_use_before_the_socket_as_the_script_does() {
        assert!(ends_with_mut_borrow("f(& mut"));
        assert!(!ends_with_mut_borrow("f(mut"));
        assert!(ends_with_drop_call("drop ("));
        assert!(!ends_with_drop_call("undrop("));
        assert!(!ends_with_let("let"));
        assert!(ends_with_let("let mut "));
    }

    #[test]
    fn released_port_judges_a_merged_test_by_its_old_path() {
        let (_, src, _) = FIXTURES[1];
        let corpus = Corpus::in_memory([
            ("crates/c/tests/it/files/a.rs", src),
            ("crates/c/tests/it/main.rs", "mod files;\n"),
            ("crates/c/src/lib.rs", "fn quiet() {}\n"),
        ]);
        let members = population(&corpus).unwrap();
        assert_eq!(
            members,
            [(
                "crates/c/tests/a.rs::t::doomed".to_string(),
                3,
                "D".to_string()
            )]
        );
        let findings = judge(&members, CLASSIFIED);
        assert!(findings[0].starts_with("crates/c/tests/a.rs:3: a released port (shape D) in `t`"));
        assert_eq!(findings.len(), 1 + CLASSIFIED.len());
    }
}
