// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `flag-precondition`: a flag the demo binary refuses without a partner is either one the
//! expansion of `args.rs` has no emission site for, or one it emits only behind a guard that
//! names the partner.
//!
//! The port of `scripts/lib/flag_precondition_gate.py`, whose docstring states where the rules
//! and the sites are derived from and what the gate does not claim. Its output is that script's,
//! byte for byte, on a tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. Comments are blanked by the language's lexer (`wz_corpus::strip`), not by
//!    `rust_comments.py`.
//! 2. A file the script reads with `read_text` and that is missing (`args.rs`, a refusal
//!    source) ends the script with a traceback; here it ends with
//!    `flag-precondition: FAIL -- <path> is not a file of the tree` on stderr, exit 1. A file
//!    that is not UTF-8 is read with its invalid bytes replaced.
//! 3. The script has no `--selftest`; the gate's [`Gate::selftest`] answers what the script
//!    answers to it, argparse's refusal. Its cargo tests drive the readers over fixtures of
//!    their own.
//! 4. `-h` wraps its text at spaces only; argparse's `textwrap` also breaks a word after a
//!    hyphen, which this docstring is full of.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, Literals};

use crate::gate::{Context, Gate, Report};
use crate::text::{py_str, py_str_list};

const DEMO_SRC: &str = "crates/wz-ap-demo/src";
const ARGS_RS: &str = "crates/wz-ap-demo/src/args.rs";
const ARGS_NAME: &str = "args.rs";

/// The Rust gate's own list of files the binary refuses from.
static REFUSAL_SOURCES_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"const REFUSAL_SOURCES: &\[&str\] = &\[(.*?)\];", pyre::S));
static INCLUDE_STR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"include_str!\("([^"]+)"\)"#, pyre::NONE));

/// Where the expansion's own source ends: every emission site is above the first test module.
const TEST_MODULE_ANCHOR: &str = "#[cfg(all(test";

static CALL_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"exp\.(pair|presence)\s*\(", pyre::NONE));
static PUSH_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"exp\.added\.push\s*\(", pyre::NONE));
/// A table-driven site's loop: an inline array, a `let` binding or a `const` table.
static FOR_TABLE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"for\s*\(([^)]*)\)\s*in\s*(\[|[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*)",
        pyre::S,
    )
});
/// A flag written as an index into a const array of flags, keyed by a loop binding.
static INDEXED_FLAG_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"([A-Z_][A-Z0-9_]*)\[\s*([a-z_][a-z0-9_]*)(?:\s+as\s+usize)?\s*\]",
        pyre::NONE,
    )
});
static IDENT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));
static STRING_FROM_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"String::from\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)",
        pyre::NONE,
    )
});
static FLAG_LITERAL_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#""(--[a-z0-9-]+)""#, pyre::NONE));
static GUARD_IDENT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b([a-z_][a-z0-9_]*)\b", pyre::NONE));

/// The facade's re-exports a table path may start with, and the crate each names.
const FACADE_CRATES: &[(&str, &str)] = &[("wz::runtime_tokio", "wz-runtime-tokio")];

/// An anchor did not resolve, or the population came back empty: the message.
type Fail = String;

/// What the gate reads: the tree, and the root its messages name absolute paths under.
struct Tree<'c> {
    corpus: &'c Corpus,
    root: String,
}

impl<'c> Tree<'c> {
    fn text(&self, path: &str) -> Result<&'c str, Fail> {
        match self.corpus.text(path) {
            Ok(Some(text)) => Ok(text),
            Ok(None) => Err(format!(
                "flag-precondition: FAIL -- {path} is not a file of the tree"
            )),
            Err(e) => Err(format!("flag-precondition: FAIL -- {e}")),
        }
    }

    fn is_file(&self, path: &str) -> bool {
        self.corpus.file(path).is_some()
    }

    fn args(&self) -> Result<&'c str, Fail> {
        self.text(ARGS_RS)
    }

    /// A path of the tree as the script prints it: under the root.
    fn absolute(&self, path: &str) -> String {
        format!("{}/{path}", self.root)
    }
}

/// The offset Python gives a byte offset of `text`: its count of characters.
fn chars_at(text: &str, at: usize) -> usize {
    text.get(..at).map_or(at, |head| head.chars().count())
}

// ── reading Rust ────────────────────────────────────────────────────

/// Every double-quoted literal, escapes left as written; naive about comments on purpose.
fn string_literals(src: &str) -> Vec<String> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut j = start;
        while j < bytes.len() && bytes[j] != b'"' {
            j += if bytes[j] == b'\\' { 2 } else { 1 };
        }
        let end = j.min(bytes.len());
        out.push(lossy(&bytes[start..end]));
        i = end + 1;
    }
    out
}

/// A run of bytes of a text that may cut a character in two at its end, as text.
fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A refusal literal with its `\\`-continuations flattened.
fn flatten(lit: &str) -> String {
    let chars: Vec<char> = lit.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if j < chars.len() && py::is_space(chars[j]) {
            while j < chars.len() && py::is_space(chars[j]) {
                j += 1;
            }
            out.push(' ');
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn first_flag(text: &str) -> Option<String> {
    let at = text.find("--")?;
    let token: String = text[at..]
        .chars()
        .take_while(|c| py::is_alnum(*c) || *c == '-')
        .collect();
    (token.chars().count() > 2).then_some(token)
}

/// The text between the `(` (or `[`, `{`) at `open` and its matching close.
fn balanced(src: &str, open: usize) -> Result<&str, Fail> {
    let bytes = src.as_bytes();
    let mut depth = 0i64;
    let mut i = open;
    let mut in_str = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if b"([{".contains(&c) {
            depth += 1;
        } else if b")]}".contains(&c) {
            depth -= 1;
            if depth == 0 {
                return Ok(src.get(open + 1..i).unwrap_or(""));
            }
        }
        i += 1;
    }
    Err(format!(
        "unbalanced parenthesis at offset {} in {ARGS_NAME}: this reader cannot see where the \
         call ends, so it must not report on it",
        chars_at(src, open)
    ))
}

/// Top-level comma split, respecting nesting and string literals.
fn split_args(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut in_str = false;
    let mut cur = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            cur.push(c);
            if c == '\\' {
                if let Some(next) = chars.get(i + 1) {
                    cur.push(*next);
                }
                i += 2;
                continue;
            }
            if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            cur.push(c);
        } else if "([{".contains(c) {
            depth += 1;
            cur.push(c);
        } else if ")]}".contains(c) {
            depth -= 1;
            cur.push(c);
        } else if c == ',' && depth == 0 {
            out.push(py::strip(&cur).to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !py::strip(&cur).is_empty() {
        out.push(py::strip(&cur).to_string());
    }
    out
}

fn as_literal(arg: &str) -> Option<String> {
    let arg = py::strip(arg);
    (arg.starts_with('"') && arg.ends_with('"') && arg.chars().count() >= 2)
        .then(|| arg[1..arg.len() - 1].to_string())
}

/// `text[:n]` of a str: its first `n` characters.
fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

// ── the two derived populations ─────────────────────────────────────

/// A file the binary refuses from: its path in the tree, and its name as the script prints it.
struct Source {
    path: String,
    name: String,
}

/// The files the binary refuses from, read out of the Rust gate's const.
fn refusal_sources(tree: &Tree) -> Result<Vec<Source>, Fail> {
    let src = tree.args()?;
    let Some(m) = REFUSAL_SOURCES_RE.search(src) else {
        return Err(format!(
            "flag-precondition: FAIL -- `const REFUSAL_SOURCES` was not found in {ARGS_NAME}. \
             That const is where the Rust gate names the files the binary refuses from, and this \
             gate reads it so the two cannot disagree. If it was renamed, move this anchor in \
             the same commit."
        ));
    };
    let names = INCLUDE_STR_RE.findall(m.g(1));
    if names.is_empty() {
        return Err(
            "flag-precondition: FAIL -- `REFUSAL_SOURCES` resolved to no \
                    `include_str!` file. An empty source list would derive zero rules and pass \
                    everything."
                .to_string(),
        );
    }
    let mut out = Vec::new();
    for name in names {
        let written = format!("{DEMO_SRC}/{name}");
        let path = py::normpath(&written);
        if !tree.is_file(&path) {
            return Err(format!(
                "flag-precondition: FAIL -- `REFUSAL_SOURCES` names {name}, which is not a file \
                 at {}.",
                tree.absolute(&written)
            ));
        }
        out.push(Source {
            name: py::basename(&written).to_string(),
            path,
        });
    }
    Ok(out)
}

/// A rule: a flag and the flag it requires.
type Rule = (String, String);

/// `(flag, needs)` pairs, and the flags whose precondition is a feature.
fn refusal_rules(texts: &[&str]) -> (Vec<Rule>, Vec<String>) {
    let mut pairs: Vec<Rule> = Vec::new();
    let mut feature_gated: Vec<String> = Vec::new();
    for text in texts {
        for lit in string_literals(text) {
            let flat = flatten(&lit);
            let body = flat.strip_prefix("wz-ap-demo: ").unwrap_or(&flat);
            let Some((before, after)) = body.split_once(" requires ") else {
                continue;
            };
            let Some(flag) = first_flag(before) else {
                continue;
            };
            if after.contains("feature") && !py::lstrip(after).starts_with("--") {
                if !feature_gated.contains(&flag) {
                    feature_gated.push(flag);
                }
                continue;
            }
            let Some(needs) = first_flag(after) else {
                continue;
            };
            let pair = (flag, needs);
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
    }
    (pairs, feature_gated)
}

/// One place the expansion can put a flag on the argv.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Site {
    flag: String,
    key: String,
    /// The resolved source text of the `blocked` argument.
    guard: String,
    /// `pair`, `presence`, `push` or `push-value`.
    kind: String,
    /// The byte offset of the call, so a binding resolves from here.
    at: usize,
}

impl Site {
    fn new(flag: &str, key: &str, guard: &str, kind: &str, at: usize) -> Site {
        Site {
            flag: flag.to_string(),
            key: key.to_string(),
            guard: guard.to_string(),
            kind: kind.to_string(),
            at,
        }
    }

    fn guarded(&self) -> bool {
        py::strip(&self.guard) != "None"
    }
}

/// `args.rs` above its first test module, comments blanked.
fn expansion_source(src: &str) -> Result<String, Fail> {
    let Some(idx) = src.find(TEST_MODULE_ANCHOR) else {
        return Err(format!(
            "flag-precondition: FAIL -- no `{TEST_MODULE_ANCHOR}` module attribute in \
             {ARGS_NAME}. This reader cuts the file there so a flag literal inside a test's shape \
             constant is never read as an emission; without the cut it would over-report \
             silently."
        ));
    };
    Ok(wz_corpus::strip(&src[..idx], Literals::Keep))
}

/// The most recent `let <name> = ...` initializer before `before`.
fn resolve_binding(src: &str, before: usize, name: &str) -> Option<String> {
    let pattern = Re::new(
        &format!(r"let\s+{}\s*(?::[^=]*)?=\s*", pyre::escape(name)),
        pyre::NONE,
    );
    let last = pattern.finditer(src.get(..before)?).last()?.end();
    let tail = &src[last..];
    let mut depth = 0i64;
    let mut in_str = false;
    for (i, c) in tail.char_indices() {
        if in_str {
            // The script's loop `continue`s on a backslash without skipping what follows it.
            if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => return Some(tail[..i].to_string()),
            _ => {}
        }
    }
    None
}

/// The initializer of a `const` table, from this file or another crate, from after its `=`.
fn resolve_const(tree: &Tree, src: &str, path: &str) -> Result<String, Fail> {
    let parts: Vec<&str> = path.split("::").collect();
    let (name, module) = parts.split_last().expect("split gives one part at least");
    let text: String = if !module.is_empty() {
        let prefix = module
            .iter()
            .take(2)
            .copied()
            .collect::<Vec<_>>()
            .join("::");
        let Some((_, krate)) = FACADE_CRATES.iter().find(|(p, _)| *p == prefix) else {
            return Err(format!(
                "flag-precondition: FAIL -- the table `{path}` starts with `{prefix}`, which \
                 this reader cannot map to a workspace crate."
            ));
        };
        let mut base = format!("crates/{krate}/src");
        for part in module.iter().skip(2) {
            base = py::join(&base, part);
        }
        let candidates = [format!("{base}.rs"), format!("{base}/mod.rs")];
        let Some(found) = candidates.iter().find(|p| tree.is_file(&py::normpath(p))) else {
            return Err(format!(
                "flag-precondition: FAIL -- the table `{path}` names a module with no file at \
                 {} or {}.",
                tree.absolute(&candidates[0]),
                tree.absolute(&candidates[1])
            ));
        };
        tree.text(&py::normpath(found))?.to_string()
    } else {
        let declared = Re::new(&format!(r"const\s+{}\s*:", pyre::escape(name)), pyre::NONE);
        if declared.is_match(src) {
            src.to_string()
        } else {
            tree.args()?.to_string()
        }
    };
    let pattern = Re::new(
        &format!(r"const\s+{}\s*:[^=]*=\s*", pyre::escape(name)),
        pyre::NONE,
    );
    match pattern.search(&text) {
        Some(m) if py::lstrip(&text[m.end()..]).starts_with('[') => Ok(text[m.end()..].to_string()),
        _ => Err(format!(
            "flag-precondition: FAIL -- no `const {name}` array literal was found for the table \
             `{path}`. The flags it emits would go uncounted."
        )),
    }
}

/// The text inside the first `[` of an initializer and its matching `]`.
fn bracketed(init: &str) -> Result<&str, Fail> {
    let open = init.find('[').expect("the caller checked a [ is there");
    balanced(init, open)
}

/// The loop bindings and the rows (as column text) of the table a site's call sits inside.
fn resolve_table(
    tree: &Tree,
    src: &str,
    call_at: usize,
    binding: &str,
) -> Result<(Vec<String>, Vec<Vec<String>>), Fail> {
    let tables = FOR_TABLE_RE.finditer(&src[..call_at]);
    for m in tables.iter().rev() {
        let names: Vec<String> = m
            .g(1)
            .split(',')
            .map(|n| py::strip(n).to_string())
            .collect();
        if !names.iter().any(|n| n == binding) {
            continue;
        }
        let iterated = m.g(2);
        let body: String = if iterated == "[" {
            balanced(src, m.end() - 1)?.to_string()
        } else if iterated.contains("::") || resolve_binding(src, m.start(), iterated).is_none() {
            let init = resolve_const(tree, src, iterated)?;
            bracketed(&init)?.to_string()
        } else {
            let init = resolve_binding(src, m.start(), iterated);
            let Some(init) = init.filter(|init| init.contains('[')) else {
                return Err(format!(
                    "flag-precondition: FAIL -- the loop at offset {} iterates `{iterated}`, and \
                     this reader found no `let` binding an array literal to that name. The flags \
                     that table emits would go uncounted.",
                    chars_at(src, m.start())
                ));
            };
            bracketed(&init)?.to_string()
        };
        let mut rows = Vec::new();
        for row in split_args(&body) {
            let row = py::strip(&row);
            if !row.starts_with('(') {
                continue;
            }
            let cols = split_args(balanced(row, 0)?);
            if cols.len() != names.len() {
                return Err(format!(
                    "flag-precondition: FAIL -- a row of the table at offset {} has {} column(s) \
                     for {} loop binding(s). This reader will not guess which column is the flag.",
                    chars_at(src, m.start()),
                    cols.len(),
                    names.len()
                ));
            }
            rows.push(cols);
        }
        if rows.is_empty() {
            return Err(format!(
                "flag-precondition: FAIL -- the table binding `{binding}` at offset {} yielded no \
                 `(key, flag)` row this reader could read. A table whose rows stopped being tuple \
                 literals needs this reader moved in the same commit.",
                chars_at(src, m.start())
            ));
        }
        return Ok((names, rows));
    }
    Err(format!(
        "flag-precondition: FAIL -- an emission site passes `{binding}` as its flag and no \
         enclosing `for (...) in [...]` table binds that name. This reader will not guess which \
         flag reaches the argv."
    ))
}

/// The guard's own source; an identifier is resolved to what it was bound to before the call.
fn guard_text(src: &str, call_at: usize, arg: &str) -> Result<String, Fail> {
    let a = py::strip(arg);
    if a != "None" && IDENT_RE.fullmatch(a).is_some() {
        return resolve_binding(src, call_at, a).ok_or_else(|| {
            format!(
                "flag-precondition: FAIL -- an emission site at offset {} guards with `{a}`, and \
                 this reader found neither a `let` for it before the call nor a loop column of \
                 that name. A guard it cannot read is a guard it must not grade.",
                chars_at(src, call_at)
            )
        });
    }
    Ok(a.to_string())
}

fn index_of(names: &[String], name: &str) -> usize {
    names
        .iter()
        .position(|n| n == name)
        .expect("the table binds the name it was found by")
}

/// Python's `int(text)` of a decimal integer.
fn py_int(text: &str) -> Option<i64> {
    let text = py::strip(text);
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// `items[i]` with Python's negative indices.
fn py_index<T>(items: &[T], i: i64) -> Option<&T> {
    let at = if i < 0 { items.len() as i64 + i } else { i };
    usize::try_from(at).ok().and_then(|at| items.get(at))
}

fn emission_sites(tree: &Tree, src: &str) -> Result<Vec<Site>, Fail> {
    let mut sites = Vec::new();
    for m in CALL_RE.finditer(src) {
        let kind = m.g(1);
        let offset = chars_at(src, m.start());
        let args = split_args(balanced(src, m.end() - 1)?);
        if args.len() < 3 {
            return Err(format!(
                "flag-precondition: FAIL -- an `exp.{kind}` call at offset {offset} has {} \
                 argument(s); this reader expects (key, flag, value, blocked).",
                args.len()
            ));
        }
        let guard = args.last().expect("three arguments at least");
        let flag_lit = as_literal(&args[1]);
        let key_lit = as_literal(&args[0]);
        if let (Some(flag), Some(key)) = (&flag_lit, &key_lit) {
            let guard = guard_text(src, m.start(), guard)?;
            sites.push(Site::new(flag, key, &guard, kind, m.start()));
            continue;
        }
        let indexed = INDEXED_FLAG_RE.fullmatch(py::strip(&args[1]));
        if let (None, Some(indexed)) = (&flag_lit, indexed) {
            let flags_init = resolve_const(tree, src, indexed.g(1))?;
            let flags: Vec<Option<String>> = split_args(bracketed(&flags_init)?)
                .iter()
                .map(|f| as_literal(f))
                .collect();
            let (names, rows) = resolve_table(tree, src, m.start(), indexed.g(2))?;
            if !names.iter().any(|n| n == "key") {
                return Err(format!(
                    "flag-precondition: FAIL -- the table behind the `exp.{kind}` call at offset \
                     {offset} binds no `key`."
                ));
            }
            let (idx_col, key_col) = (index_of(&names, indexed.g(2)), index_of(&names, "key"));
            for cols in rows {
                let key = as_literal(&cols[key_col]);
                let flag = py_int(&cols[idx_col])
                    .and_then(|i| py_index(&flags, i))
                    .cloned()
                    .flatten();
                let (Some(flag), Some(key)) = (flag, key) else {
                    return Err(format!(
                        "flag-precondition: FAIL -- a row of the table behind offset {offset} does \
                         not index a literal flag in `{}` ({}).",
                        indexed.g(1),
                        py_str_list(&cols)
                    ));
                };
                let guard = guard_text(src, m.start(), guard)?;
                sites.push(Site::new(&flag, &key, &guard, kind, m.start()));
            }
            continue;
        }
        if let Some(flag_lit) = flag_lit {
            return Err(format!(
                "flag-precondition: FAIL -- an `exp.{kind}` call at offset {offset} names flag \
                 `{flag_lit}` with a key this reader cannot resolve."
            ));
        }
        let binding = py::strip(&args[1]);
        let (names, rows) = resolve_table(tree, src, m.start(), binding)?;
        let flag_col = index_of(&names, binding);
        if !names.iter().any(|n| n == "key") {
            return Err(format!(
                "flag-precondition: FAIL -- the table behind the `exp.{kind}` call at offset \
                 {offset} binds no `key`, so this reader cannot name the config key that emits \
                 the flag."
            ));
        }
        let key_col = index_of(&names, "key");
        let guard_name = py::strip(guard);
        let guard_col = names.iter().position(|n| n == guard_name);
        for cols in rows {
            let (Some(flag), Some(key)) = (as_literal(&cols[flag_col]), as_literal(&cols[key_col]))
            else {
                return Err(format!(
                    "flag-precondition: FAIL -- a row of the table behind offset {offset} has a \
                     non-literal key or flag ({}, {}). Skipping it would drop an emission from \
                     the population.",
                    py_str(&cols[key_col]),
                    py_str(&cols[flag_col])
                ));
            };
            let row_guard = match guard_col {
                Some(col) => cols[col].clone(),
                None => guard_text(src, m.start(), guard)?,
            };
            sites.push(Site::new(&flag, &key, &row_guard, kind, m.start()));
        }
    }
    for m in PUSH_RE.finditer(src) {
        let arg = py::strip(balanced(src, m.end() - 1)?);
        let lit = if arg.contains("\"--") {
            first_flag(arg)
        } else {
            None
        };
        if let Some(lit) = lit {
            sites.push(Site::new(&lit, "(endpoint arm)", "None", "push", 0));
            continue;
        }
        if let Some(inner) = STRING_FROM_RE.fullmatch(arg) {
            let name = inner.g(1);
            let Some(init) = resolve_binding(src, m.start(), name) else {
                return Err(format!(
                    "flag-precondition: FAIL -- a raw `added.push` at offset {} pushes `{name}`, \
                     and this reader found no `let` for it. A flag reaching the argv through a \
                     binding this gate cannot resolve is exactly the emission it would miss.",
                    chars_at(src, m.start())
                ));
            };
            let flags = FLAG_LITERAL_RE.findall(&init);
            if flags.is_empty() {
                return Err(format!(
                    "flag-precondition: FAIL -- the binding behind the `added.push` at offset {} \
                     names no flag literal.",
                    chars_at(src, m.start())
                ));
            }
            for flag in flags {
                sites.push(Site::new(&flag, "(endpoint arm)", "None", "push", 0));
            }
            continue;
        }
        sites.push(Site::new("", "(value)", arg, "push-value", 0));
    }
    Ok(sites)
}

// ── the checks ──────────────────────────────────────────────────────

/// How the site's guard names the partner: directly, via a binding, or not.
fn partner_naming(site: &Site, needs: &str, src: &str) -> String {
    if site.guard.contains(needs) {
        return "named in the guard".to_string();
    }
    for ident in GUARD_IDENT_RE.findall(&site.guard) {
        if let Some(init) = resolve_binding(src, site.at, &ident) {
            if !init.is_empty() && init.contains(needs) {
                return format!("named through `{ident}`");
            }
        }
    }
    "not named textually".to_string()
}

/// What the gate derives before it judges: the rules, the sources they came from, and the
/// sites with the expansion's source.
struct Derived {
    sources: Vec<Source>,
    rules: Vec<Rule>,
    feature_gated: Vec<String>,
    src: String,
    sites: Vec<Site>,
}

fn derive(tree: &Tree) -> Result<Derived, Fail> {
    let sources = refusal_sources(tree)?;
    let texts = sources
        .iter()
        .map(|s| tree.text(&s.path))
        .collect::<Result<Vec<&str>, Fail>>()?;
    let (rules, feature_gated) = refusal_rules(&texts);
    let src = expansion_source(tree.args()?)?;
    let sites = emission_sites(tree, &src)?;
    Ok(Derived {
        sources,
        rules,
        feature_gated,
        src,
        sites,
    })
}

/// The script's `main` after its argparse.
fn run(tree: &Tree, verbose: bool) -> Report {
    let d = match derive(tree) {
        Ok(d) => d,
        Err(message) => return Report::refused(message),
    };
    let flag_sites: Vec<&Site> = d.sites.iter().filter(|s| !s.flag.is_empty()).collect();
    let value_pushes: Vec<&Site> = d.sites.iter().filter(|s| s.flag.is_empty()).collect();
    if d.rules.is_empty() {
        let names: Vec<&str> = d.sources.iter().map(|s| s.name.as_str()).collect();
        return Report::refused(format!(
            "flag-precondition: FAIL -- no `<flag> requires <flag>` refusal was derived from {}. \
             With no rules every site below would pass unexamined.",
            names.join(", ")
        ));
    }
    if flag_sites.is_empty() {
        return Report::refused(format!(
            "flag-precondition: FAIL -- no emission site was derived from {ARGS_NAME}. A \
             population of zero is the shape where a broken reader reports everything covered."
        ));
    }
    let ruled: Vec<&str> = d.rules.iter().map(|(flag, _)| flag.as_str()).collect();
    let mut failures = Vec::new();
    let mut guarded_by_rule = Vec::new();
    for (flag, needs) in &d.rules {
        for site in flag_sites.iter().filter(|s| &s.flag == flag) {
            if !site.guarded() {
                failures.push(format!(
                    "{} emits `{flag}` with no precondition (`blocked: None`), and the binary \
                     refuses `{flag}` without `{needs}`. A stock config naming that key expands \
                     into a node that exits(2) -- R311y844's defect, in a new place. Give the site \
                     a `blocked` guard, or say why the refusal cannot reach it.",
                    site.key
                ));
                continue;
            }
            let naming = partner_naming(site, needs, &d.src);
            if naming == "not named textually" {
                failures.push(format!(
                    "{} emits `{flag}` behind a guard that never names `{needs}`, which is the \
                     flag the binary refuses it without. The guard reads `{}`. Name the partner \
                     in the guard, or through one binding, so the precondition is checkable where \
                     it is written.",
                    site.key,
                    head(py::strip(&site.guard), 60)
                ));
                continue;
            }
            guarded_by_rule.push(format!("{flag} <- {} ({naming})", site.key));
        }
    }
    let no_site: Vec<String> = d
        .rules
        .iter()
        .filter(|(flag, _)| !flag_sites.iter().any(|s| &s.flag == flag))
        .map(|(flag, needs)| format!("{flag} requires {needs}"))
        .collect();
    let guarded_other: Vec<&&Site> = flag_sites
        .iter()
        .filter(|s| s.guarded() && !ruled.contains(&s.flag.as_str()))
        .collect();
    let unguarded_free: Vec<&&Site> = flag_sites
        .iter()
        .filter(|s| !s.guarded() && !ruled.contains(&s.flag.as_str()))
        .collect();
    let ruled_sites = flag_sites
        .iter()
        .filter(|s| ruled.contains(&s.flag.as_str()))
        .count();
    let accounted = guarded_other.len() + unguarded_free.len() + ruled_sites;
    if accounted != flag_sites.len() {
        return Report::refused(format!(
            "flag-precondition: FAIL -- {accounted} site(s) classified of {}. The classes are \
             meant to partition the population; one that does not is a reader with a blind spot.",
            flag_sites.len()
        ));
    }
    let mut report = Report::default();
    let names: Vec<&str> = d.sources.iter().map(|s| s.name.as_str()).collect();
    report.out(format!(
        "flag-precondition: {} rule(s) from {}; {} emission site(s) in {ARGS_NAME}",
        d.rules.len(),
        names.join("+"),
        flag_sites.len()
    ));
    report.out(format!(
        "  sites: {ruled_sites} guarded against a rule, {} guarded for a reason the binary does \
         not refuse, {} unguarded and unrefused",
        guarded_other.len(),
        unguarded_free.len()
    ));
    report.out(format!(
        "  rules: {} reach a site, {} have no site in this source, {} are about a cargo feature",
        guarded_by_rule.len(),
        no_site.len(),
        d.feature_gated.len()
    ));
    for line in &guarded_by_rule {
        report.out(format!("    rule-site {line}"));
    }
    for line in &no_site {
        report.out(format!(
            "    no site   {line} -- the expansion has no place that emits it"
        ));
    }
    if verbose {
        for site in &guarded_other {
            report.out(format!(
                "    other     {} <- {}: {}",
                site.flag,
                site.key,
                head(py::strip(&site.guard), 70)
            ));
        }
        for site in &unguarded_free {
            report.out(format!("    free      {} <- {}", site.flag, site.key));
        }
        for site in &value_pushes {
            report.out(format!(
                "    value     push {}",
                head(py::strip(&site.guard), 60)
            ));
        }
    }
    if !failures.is_empty() {
        report.err("");
        report.err("flag-precondition: FAIL");
        for line in &failures {
            report.err(format!("  {line}"));
        }
        report.code = 1;
    }
    report
}

const PARSER: argparse::Parser = argparse::Parser {
    prog: "flag_precondition_gate.py",
    description: DOC,
    opts: &[argparse::Opt {
        name: "--verbose",
        metavar: None,
        help: "",
        grouped: false,
    }],
    required: false,
};

/// The script's docstring, which its argparse prints as the description.
const DOC: &str = r#"R2144 (no register item) — THE PRECONDITION SET, DERIVED FROM BOTH SIDES.

The citation is `no register item` for the reason its siblings give: the item
this closes -- unregistered open-debt item 218 -- lives in the agent-memory
register, which has no store id for `gate_provenance_lint.py` to resolve. The
item is named in prose throughout this header.

## The defect, and why its neighbour does not already cover it

R311y844 found the shape by TRIPPING OVER IT three times: the expansion emitted
`--scout-timeout-ms` unconditionally, and `main` refuses that flag without
`--scout`, so a VALID stock config expanded into a node that exits(2). The three
kinds of precondition it hit -- a cargo feature, a sibling flag, an endpoint
scheme -- were each found by RUNNING the demo, never by reading it.

R2140 (item 219) built the dynamic half:
`every_flag_the_expansion_emits_carries_the_precondition_main_refuses_without`
expands each fixture row in three shapes and asserts the resulting argv carries
the partner. That gate is real and this one does not replace it. But it can only
judge a rule some shape actually STAGES, and measured on this tree it stages 3
of 11:

    argv-precondition: 11 rule(s) ... 34 check(s) over 32 row(s) x 3 shape(s)
      skip --autoconnect-strategy       — no shape emits it
      skip --reconnect                  — no shape emits it
      ... (8 of the 11)

Item 218 is exactly that skip bucket. "No shape emits it" is an OBSERVATION, and
it lumps three different facts under one sentence: the expansion has no emission
site for the flag at all; it has one that this build's features compile out; or
it has one and the fixture table simply never triggers it. Only the third is a
hole, and the sentence cannot tell you which you are looking at. Measured while
building this: SEVEN of those eight flags have no site anywhere in `args.rs`,
and `--scout-autoconnect-strategy` HAS one (`args.rs:988`) -- so today the bucket
is already six parts derivable fact and one part accident.

## What this derives, and from where

Both sides are on disk, so neither has to be staged:

  * the RULES come from the same files the Rust gate reads, and that file list is
    read out of ITS `REFUSAL_SOURCES` const rather than copied -- so a third
    source joins both readers at once, or this one fails loudly;
  * the SITES come from `args.rs`: every `Expansion::pair` / `Expansion::presence`
    call and every raw `added.push`, with the table-driven ones resolved through
    the `for (key, flag, ...) in [...]` literal they loop over. R2140 measured
    what happens to a reader that does not do this: a regex over
    `exp.pair("k", "--flag"` literals missed 22 emissions and reported a
    population of 3.

The invariant is then decidable WITHOUT running anything:

    a flag the binary refuses without a partner is either one the expansion has
    no site for, or one it emits only behind a guard.

That is the y844 defect, statically. It does not say the guard is the RIGHT one
-- that is the dynamic gate's half, when a shape reaches it -- and the breakdown
below prints, for every guarded site, whether the partner is named in the guard
directly, through one binding, or not textually at all.

## What it will not tell you, stated rather than hidden

A precondition the binary does not enforce BY REFUSING is not in the derived
rule set. `--tls-ca` is the standing example: emitting it into a run with no
`tls/` link opens a file for nothing, and `main` refuses nothing, so its guard
(`names_scheme` in `args.rs`, which withholds the key from a run whose endpoints
name no link of the flag's scheme) lands in the "guarded for a reason the binary
does not refuse" class rather than against a rule. Deriving THAT class needs an oracle for what
the binary DOES with a flag, not for what it refuses -- a different seam.

Every anchor is a HARD FAIL when it does not resolve, and an empty population is
a failure rather than a clean run. A gate that cannot find its subject must not
report on it.

Usage:
    python3 scripts/lib/flag_precondition_gate.py [--verbose]
"#;

/// The gate.
pub struct FlagPrecondition;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &FlagPrecondition;

fn tree_of(cx: &Context) -> Result<Tree<'_>, Report> {
    match cx.corpus() {
        Ok(corpus) => Ok(Tree {
            corpus,
            root: cx.root().display().to_string(),
        }),
        Err(e) => Err(Report::refused(format!("flag-precondition: FAIL -- {e}"))),
    }
}

impl Gate for FlagPrecondition {
    fn python(&self) -> &'static str {
        "scripts/lib/flag_precondition_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match tree_of(cx) {
            Ok(tree) => run(&tree, false),
            Err(report) => report,
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let parsed = match PARSER.parse(argv) {
            Ok(parsed) => parsed,
            Err(report) => return report,
        };
        let verbose = parsed.iter().any(|(name, _)| *name == "--verbose");
        match tree_of(cx) {
            Ok(tree) => run(&tree, verbose),
            Err(report) => report,
        }
    }
}

/// The script's argparse, mirrored: its options, its one mutually exclusive group, its usage,
/// its help and the errors it ends with, as Python 3.12 writes them.
mod argparse {
    use crate::gate::Report;

    /// One option: its long name, the metavar of its value when it takes one, its help, and
    /// whether it is in the parser's mutually exclusive group.
    #[derive(Clone, Copy)]
    pub struct Opt {
        pub name: &'static str,
        pub metavar: Option<&'static str>,
        pub help: &'static str,
        pub grouped: bool,
    }

    /// A parser: the program's name, its description, its options in the order they were
    /// added, and whether its group is required.
    pub struct Parser {
        pub prog: &'static str,
        pub description: &'static str,
        pub opts: &'static [Opt],
        pub required: bool,
    }

    /// Each option given, with its value, in the order given.
    pub type Parsed = Vec<(&'static str, Option<String>)>;

    /// How argparse sorts one argument before it acts on any.
    #[derive(Clone)]
    enum Kind {
        Known(&'static str, Option<String>),
        Unknown,
        Positional,
    }

    impl Parser {
        fn part(opt: &Opt) -> String {
            match opt.metavar {
                Some(m) => format!("{} {m}", opt.name),
                None => opt.name.to_string(),
            }
        }

        /// The usage line, wrapped as argparse wraps it at 78 columns.
        pub fn usage(&self) -> String {
            let mut parts = vec!["[-h]".to_string()];
            let grouped: Vec<String> = self
                .opts
                .iter()
                .filter(|o| o.grouped)
                .map(Self::part)
                .collect();
            if !grouped.is_empty() {
                let inner = grouped.join(" | ");
                parts.push(if self.required {
                    format!("({inner})")
                } else {
                    format!("[{inner}]")
                });
            }
            parts.extend(
                self.opts
                    .iter()
                    .filter(|o| !o.grouped)
                    .map(|o| format!("[{}]", Self::part(o))),
            );
            let prefix = "usage: ";
            let one = format!("{prefix}{} {}", self.prog, parts.join(" "));
            if one.len() <= 78 {
                return one;
            }
            let indent = prefix.len() + self.prog.len() + 1;
            let mut lines: Vec<String> = Vec::new();
            let mut line: Vec<String> = vec![self.prog.to_string()];
            let mut len = prefix.len() - 1 + self.prog.len() + 1;
            for part in parts {
                if len + 1 + part.len() > 78 && !line.is_empty() {
                    lines.push(line.join(" "));
                    line = Vec::new();
                    len = indent - 1;
                }
                len += part.len() + 1;
                line.push(part);
            }
            lines.push(line.join(" "));
            let pad = format!("\n{}", " ".repeat(indent));
            format!("{prefix}{}", lines.join(&pad))
        }

        /// What -h prints.
        pub fn help(&self) -> String {
            let mut out = format!("{}\n\n", self.usage());
            let description = wrap(self.description, 78);
            if !description.is_empty() {
                for line in description {
                    out.push_str(&line);
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str("options:\n");
            let mut rows = vec![("-h, --help".to_string(), "show this help message and exit")];
            rows.extend(self.opts.iter().map(|o| (Self::part(o), o.help)));
            let widest = rows.iter().map(|(i, _)| i.len() + 2).max().unwrap_or(0);
            let at = (widest + 2).min(24);
            for (invocation, help) in rows {
                let lines = wrap(help, 78usize.saturating_sub(at).max(11));
                let Some((first, rest)) = lines.split_first() else {
                    out.push_str(&format!("  {invocation}\n"));
                    continue;
                };
                if invocation.len() <= at - 4 {
                    out.push_str(&format!("  {invocation:<w$}  {first}\n", w = at - 4));
                } else {
                    out.push_str(&format!("  {invocation}\n{}{first}\n", " ".repeat(at)));
                }
                for line in rest {
                    out.push_str(&format!("{}{line}\n", " ".repeat(at)));
                }
            }
            out
        }

        fn error(&self, message: &str) -> Report {
            Report::usage_error(&self.usage(), self.prog, message)
        }

        fn kind(&self, arg: &str) -> Result<Kind, Report> {
            if arg == "-h" || arg == "--help" {
                return Ok(Kind::Known("--help", None));
            }
            if !arg.starts_with('-') || arg.len() == 1 {
                return Ok(Kind::Positional);
            }
            if !arg.starts_with("--") {
                let negative = negative_number(arg);
                return Ok(if negative || arg.contains(' ') {
                    Kind::Positional
                } else {
                    Kind::Unknown
                });
            }
            let names = std::iter::once("--help").chain(self.opts.iter().map(|o| o.name));
            let (flag, value) = match arg.split_once('=') {
                Some((f, v)) => (f, Some(v.to_string())),
                None => (arg, None),
            };
            if let Some(exact) = names.clone().find(|n| *n == flag) {
                return Ok(Kind::Known(exact, value));
            }
            let matches: Vec<&'static str> = names.filter(|n| n.starts_with(flag)).collect();
            match matches.as_slice() {
                [] if arg.contains(' ') => Ok(Kind::Positional),
                [] => Ok(Kind::Unknown),
                [one] => Ok(Kind::Known(one, value)),
                many => Err(self.error(&format!(
                    "ambiguous option: {arg} could match {}",
                    many.join(", ")
                ))),
            }
        }

        /// The options argparse reads from argv, or the report it ends with: the help (exit 0)
        /// or an error (exit 2).
        pub fn parse(&self, argv: &[String]) -> Result<Parsed, Report> {
            let kinds = argv
                .iter()
                .map(|arg| self.kind(arg))
                .collect::<Result<Vec<Kind>, Report>>()?;
            let mut parsed: Parsed = Vec::new();
            let mut extras: Vec<&str> = Vec::new();
            let mut seen: Vec<&'static str> = Vec::new();
            let mut i = 0;
            while i < argv.len() {
                let (name, explicit) = match &kinds[i] {
                    Kind::Known(name, explicit) => (*name, explicit.clone()),
                    _ => {
                        extras.push(&argv[i]);
                        i += 1;
                        continue;
                    }
                };
                if name == "--help" {
                    if let Some(value) = explicit {
                        return Err(self.error(&format!(
                            "argument -h/--help: ignored explicit argument '{value}'"
                        )));
                    }
                    return Err(Report {
                        stdout: self.help(),
                        ..Report::default()
                    });
                }
                let opt = self
                    .opts
                    .iter()
                    .find(|o| o.name == name)
                    .expect("a name of the parser's");
                let value = match (opt.metavar, explicit) {
                    (None, Some(value)) => {
                        return Err(self.error(&format!(
                            "argument {name}: ignored explicit argument '{value}'"
                        )))
                    }
                    (None, None) => None,
                    (Some(_), Some(value)) => Some(value),
                    (Some(_), None) => match kinds.get(i + 1) {
                        Some(Kind::Positional) => {
                            i += 1;
                            Some(argv[i].clone())
                        }
                        _ => {
                            return Err(
                                self.error(&format!("argument {name}: expected one argument"))
                            )
                        }
                    },
                };
                if opt.grouped {
                    if let Some(other) = seen.iter().find(|o| **o != name) {
                        return Err(self.error(&format!(
                            "argument {name}: not allowed with argument {other}"
                        )));
                    }
                    if !seen.contains(&name) {
                        seen.push(name);
                    }
                }
                parsed.push((name, value));
                i += 1;
            }
            if self.required && seen.is_empty() {
                let names: Vec<&str> = self
                    .opts
                    .iter()
                    .filter(|o| o.grouped)
                    .map(|o| o.name)
                    .collect();
                return Err(self.error(&format!(
                    "one of the arguments {} is required",
                    names.join(" ")
                )));
            }
            if !extras.is_empty() {
                return Err(self.error(&format!("unrecognized arguments: {}", extras.join(" "))));
            }
            Ok(parsed)
        }
    }

    /// Whether argparse reads an argument as a negative number (`^-\d+$|^-\d*\.\d+$`).
    fn negative_number(arg: &str) -> bool {
        let Some(body) = arg.strip_prefix('-') else {
            return false;
        };
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        match body.split_once('.') {
            None => !body.is_empty() && digits(body),
            Some((whole, frac)) => digits(whole) && !frac.is_empty() && digits(frac),
        }
    }

    /// The text cut into lines of at most `width` characters at runs of whitespace.
    pub fn wrap(text: &str, width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_ascii_whitespace() {
            if line.is_empty() {
                line.push_str(word);
            } else if line.chars().count() + 1 + word.chars().count() <= width {
                line.push(' ');
                line.push_str(word);
            } else {
                lines.push(std::mem::take(&mut line));
                line.push_str(word);
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN_RS: &str = concat!(
        "fn main() {\n",
        "    refuse(\"wz-ap-demo: --scout-timeout-ms requires --scout\");\n",
        "    refuse(\"--alpha requires \\\n         --gamma\");\n",
        "    refuse(\"--tls-ca requires the tls feature\");\n",
        "    refuse(\"--scout-timeout-ms requires --scout\");\n",
        "}\n",
    );

    const ARGS: &str = concat!(
        "const REFUSAL_SOURCES: &[&str] = &[include_str!(\"main.rs\"), include_str!(\"args.rs\")];\n",
        "fn expand(exp: &mut Expansion, scout: bool) {\n",
        "    let blocked = (!scout).then_some(\"--scout\");\n",
        "    exp.pair(\"scout_timeout\", \"--scout-timeout-ms\", v, blocked);\n",
        "    exp.pair(\"bare\", \"--bare\", v, None);\n",
        "    // exp.pair(\"commented\", \"--gone\", v, None);\n",
        "    for (key, flag, value) in [(\"a\", \"--alpha\", 1), (\"b\", \"--beta\", 2)] {\n",
        "        exp.presence(key, flag, value, None);\n",
        "    }\n",
        "    exp.added.push(String::from(\"--storage-host\"));\n",
        "    exp.added.push(eps.join(\",\"));\n",
        "}\n",
        "#[cfg(all(test, feature = \"x\"))]\n",
        "mod tests {\n    fn t() { exp.pair(\"t\", \"--test-only\", v, None); }\n}\n",
    );

    fn fixture() -> Corpus {
        Corpus::in_memory([
            ("crates/wz-ap-demo/src/main.rs", MAIN_RS),
            ("crates/wz-ap-demo/src/args.rs", ARGS),
        ])
    }

    fn tree(corpus: &Corpus) -> Tree<'_> {
        Tree {
            corpus,
            root: "/root".to_string(),
        }
    }

    #[test]
    fn flag_precondition_reads_literals_and_flattens_continuations() {
        assert_eq!(
            string_literals(r#"a "x\"y" b "z"#),
            vec![r#"x\"y"#.to_string(), "z".to_string()]
        );
        assert_eq!(flatten("a\\\n    b"), "a b");
        assert_eq!(flatten("a \\\n    b"), "a  b");
        assert_eq!(
            first_flag("use --scout-ms now"),
            Some("--scout-ms".to_string())
        );
        assert_eq!(first_flag("a -- b"), None);
        assert_eq!(
            split_args(r#""a,b", (c, d), [e]"#),
            vec![r#""a,b""#, "(c, d)", "[e]"]
        );
        assert_eq!(balanced("f(a(b)c)", 1).unwrap(), "a(b)c");
        assert!(balanced("f(a", 1).is_err());
    }

    #[test]
    fn flag_precondition_derives_the_rules_from_the_refusal_sources() {
        let corpus = fixture();
        let tree = tree(&corpus);
        let sources = refusal_sources(&tree).unwrap();
        let names: Vec<&str> = sources.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["main.rs", "args.rs"]);
        let texts: Vec<&str> = sources
            .iter()
            .map(|s| tree.text(&s.path).unwrap())
            .collect();
        let (rules, feature) = refusal_rules(&texts);
        assert_eq!(
            rules,
            vec![
                ("--scout-timeout-ms".to_string(), "--scout".to_string()),
                ("--alpha".to_string(), "--gamma".to_string())
            ]
        );
        assert_eq!(feature, vec!["--tls-ca".to_string()]);
    }

    #[test]
    fn flag_precondition_derives_every_site_above_the_test_module() {
        let corpus = fixture();
        let tree = tree(&corpus);
        let src = expansion_source(ARGS).unwrap();
        let sites = emission_sites(&tree, &src).unwrap();
        let flags: Vec<(&str, &str, bool)> = sites
            .iter()
            .map(|s| (s.flag.as_str(), s.key.as_str(), s.guarded()))
            .collect();
        assert_eq!(
            flags,
            [
                ("--scout-timeout-ms", "scout_timeout", true),
                ("--bare", "bare", false),
                ("--alpha", "a", false),
                ("--beta", "b", false),
                ("--storage-host", "(endpoint arm)", false),
                ("", "(value)", true),
            ]
        );
        assert_eq!(sites[0].guard, "(!scout).then_some(\"--scout\")");
        assert_eq!(
            partner_naming(&sites[0], "--scout", &src),
            "named in the guard"
        );
    }

    #[test]
    fn flag_precondition_refuses_an_unguarded_site_of_a_rule() {
        let corpus = fixture();
        let report = run(&tree(&corpus), true);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout.lines().next().unwrap(),
            "flag-precondition: 2 rule(s) from main.rs+args.rs; 5 emission site(s) in args.rs"
        );
        assert!(report.stdout.contains(
            "  sites: 2 guarded against a rule, 0 guarded for a reason the binary does not refuse, 3 unguarded and unrefused\n"
        ));
        assert!(report
            .stdout
            .contains("    rule-site --scout-timeout-ms <- scout_timeout (named in the guard)\n"));
        assert!(report
            .stdout
            .contains("    value     push eps.join(\",\")\n"));
        assert!(report
            .stderr
            .starts_with("\nflag-precondition: FAIL\n  a emits `--alpha` with no precondition"));
    }

    #[test]
    fn flag_precondition_refuses_a_lost_anchor() {
        let corpus = Corpus::in_memory([("crates/wz-ap-demo/src/args.rs", "fn f() {}\n")]);
        let report = run(&tree(&corpus), false);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "flag-precondition: FAIL -- `const REFUSAL_SOURCES` was not found in args.rs."
        ));
        let missing = Corpus::in_memory([(
            "crates/wz-ap-demo/src/args.rs",
            "const REFUSAL_SOURCES: &[&str] = &[include_str!(\"gone.rs\")];\n",
        )]);
        let report = run(&tree(&missing), false);
        assert_eq!(
            report.stderr,
            "flag-precondition: FAIL -- `REFUSAL_SOURCES` names gone.rs, which is not a file at /root/crates/wz-ap-demo/src/gone.rs.\n"
        );
    }

    #[test]
    fn flag_precondition_resolves_a_table_bound_to_a_name_and_a_const() {
        let src = concat!(
            "const FLAGS: [&str; 2] = [\"--x\", \"--y\"];\n",
            "fn f() {\n",
            "    let table: [(&str, &str); 1] = [(\"k\", \"--named\")];\n",
            "    for (key, flag) in table {\n",
            "        exp.pair(key, flag, v, None);\n",
            "    }\n",
            "    for (key, byte) in KEYS {\n",
            "        exp.pair(key, FLAGS[byte as usize], v, None);\n",
            "    }\n",
            "}\n",
            "const KEYS: [(&str, u8); 2] = [(\"p\", 1), (\"q\", -2)];\n",
        );
        let corpus = Corpus::in_memory([("crates/wz-ap-demo/src/args.rs", src)]);
        let sites = emission_sites(&tree(&corpus), src).unwrap();
        let got: Vec<(&str, &str)> = sites
            .iter()
            .map(|s| (s.flag.as_str(), s.key.as_str()))
            .collect();
        assert_eq!(got, [("--named", "k"), ("--y", "p"), ("--x", "q")]);
    }

    #[test]
    fn flag_precondition_mirrors_its_argparse() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.selftest(&cx);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: flag_precondition_gate.py [-h] [--verbose]\n\
             flag_precondition_gate.py: error: unrecognized arguments: --selftest\n"
        );
        let help = GATE.main(&cx, &["--help".to_string()]);
        assert!(help.stdout.starts_with(
            "usage: flag_precondition_gate.py [-h] [--verbose]\n\nR2144 (no register item)"
        ));
        assert!(help
            .stdout
            .ends_with("options:\n  -h, --help  show this help message and exit\n  --verbose\n"));
    }
}
