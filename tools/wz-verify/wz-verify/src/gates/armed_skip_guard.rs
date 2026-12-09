// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `armed_skip_guard`: an arming flag has to be read on every branch that declines to run.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! armed_skip_guard`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's. Its findings and its OK line go to
//! stdout.
//!
//! # The rule
//!
//! An arming flag is read on every branch that declines to run. A lane that needs a machine-local
//! oracle skips when it is absent, and its `WZ_..._REQUIRE` flag turns that skip into a failure on
//! the job that provisions it; the flag read at one decline and not at another lets an armed lane
//! pass having run nothing. Three populations are derived, with no exemption table: the declines
//! guarded by a flag (GUARD), the flags each lane consumes (CONSUME) and the lanes that run (LIVE),
//! and each must be non-empty; a decline in an armed lane that does not read the flag is a finding.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's: the tracked ones and the untracked ones git does not ignore. The
//!    script lists the shell scripts and the lane surface with `git ls-files` (tracked only) and
//!    the Python gates with `rglob` (ignored ones too). A shell script that is not UTF-8 is a
//!    finding of the script's ("is unreadable"); here it is read with an invalid sequence replaced.
//! 2. The names a Python source names (its code and comments, not its string literals) are read by
//!    a scanner of string literals rather than by `tokenize`: an f-string's text is named in both,
//!    and here a plain string nested in an f-string's replacement field is named too, where
//!    `tokenize` reads it as a STRING token. A source `tokenize` refuses ends the script with a
//!    traceback; here it is scanned.
//! 3. A Python source the grammar refuses is reported with the corpus parser's message, not
//!    CPython's `SyntaxError` text.
//! 4. When one line calls two arming helpers, they are reported in the order of their names; the
//!    script reports them in its set's order.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::ast::{Id, Tree, C, K};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".github", "crates", "scripts"],
    env: &[],
    outside: &[],
};

static HANDLE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bWZ_[A-Z0-9_]*_REQUIRE\b", pyre::NONE));
static FUNC: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:function\s+)?([A-Za-z0-9_]+)\s*\(\)\s*\{\s*$",
        pyre::NONE,
    )
});
static SKIP_NOTICE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bSKIP\b", pyre::NONE));
static REPORTS_FAILURE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\breturn\s+[1-9]|\bexit\s+[1-9]|\bfail=1\b|\brc=1\b|\breturn\s+\"?\$fail"#,
        pyre::NONE,
    )
});
static CONSUMED: LazyLock<[Re; 4]> = LazyLock::new(|| {
    [
        Re::new(r"\|\||&&", pyre::NONE),
        Re::new(r"^\s*(?:if|while|until)\b", pyre::NONE),
        Re::new(r"^\s*!\s", pyre::NONE),
        Re::new(r";\s*return\s+\$\?", pyre::NONE),
    ]
});
/// A leg of a ledger (`_runci_leg <name> [--after <legs>] -- <command>`) and the first word of
/// its command: the ledger reads that command's status and fails the lane on it.
static LEG_COMMAND: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*_runci_leg\s+\S+(?:\s+--after\s+\S+)?\s+--\s+([A-Za-z0-9_]+)(?:\s|$)",
        pyre::NONE,
    )
});
static CLOSER: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(fi|done|esac)\b", pyre::NONE));
static ELSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(else|elif)\b", pyre::NONE));
static BRACE_CLOSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}\s*$", pyre::NONE));
static THEN: LazyLock<Re> = LazyLock::new(|| Re::new(r";\s*then\s*$", pyre::NONE));
static DO: LazyLock<Re> = LazyLock::new(|| Re::new(r";\s*do\s*$", pyre::NONE));
static CASE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bcase\b.*\bin\s*$", pyre::NONE));
static ALIAS: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b([a-z_][a-z0-9_]*)=", pyre::NONE));
static RETURN_1: LazyLock<Re> = LazyLock::new(|| Re::new(r"\breturn\s+1\b", pyre::NONE));

/// One unit of a shell script: a line with its continuations folded in.
#[derive(Clone, Debug)]
struct Line {
    number: usize,
    text: String,
    block: usize,
    ancestry: Vec<usize>,
    scope: String,
}

impl Line {
    fn comment(&self) -> bool {
        py::lstrip(&self.text).starts_with('#')
    }
}

/// Backslash-continued lines folded into one unit, keyed by the first line's number.
fn units(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut buf: Option<String> = None;
    let mut start = 0;
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let current = match buf.take() {
            None => {
                start = number;
                line.to_string()
            }
            Some(b) => format!("{b} {}", py::strip(line)),
        };
        if py::rstrip(line).ends_with('\\') {
            let trimmed = py::rstrip(&current);
            buf = Some(trimmed[..trimmed.len() - 1].to_string());
            continue;
        }
        out.push((start, current));
    }
    if let Some(b) = buf {
        out.push((start, b));
    }
    out
}

/// Every unit with its innermost block and the chain of blocks enclosing it.
fn parse(text: &str) -> Vec<Line> {
    let mut stack = vec![0usize];
    let mut scope = vec!["<top>".to_string()];
    let mut next = 1;
    let mut out = Vec::new();
    let line = |number: usize, text: &str, stack: &[usize], scope: &[String]| Line {
        number,
        text: text.to_string(),
        block: *stack.last().expect("the top block"),
        ancestry: stack.to_vec(),
        scope: scope.last().expect("the top scope").clone(),
    };
    for (number, text) in units(text) {
        let stripped = py::strip(&text);
        if stripped.starts_with('#') {
            out.push(line(number, &text, &stack, &scope));
            continue;
        }
        if CLOSER.match_(stripped).is_some() {
            if stack.len() > 1 {
                stack.pop();
            }
        } else if ELSE.match_(stripped).is_some() {
            if stack.len() > 1 {
                stack.pop();
            }
            stack.push(next);
            next += 1;
        } else if BRACE_CLOSE.match_(stripped).is_some() && scope.len() > 1 {
            scope.pop();
            if stack.len() > 1 {
                stack.pop();
            }
        }
        out.push(line(number, &text, &stack, &scope));
        if let Some(m) = FUNC.match_(stripped) {
            scope.push(m.g(1).to_string());
            stack.push(next);
            next += 1;
            continue;
        }
        if THEN.is_match(stripped)
            || stripped == "then"
            || DO.is_match(stripped)
            || stripped == "do"
            || CASE.is_match(stripped)
        {
            stack.push(next);
            next += 1;
        }
    }
    out
}

/// The units of each scope, scopes in the order they first appear.
fn scopes(lines: &[Line]) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        match out.iter_mut().find(|(name, _)| *name == line.scope) {
            Some((_, body)) => body.push(index),
            None => out.push((line.scope.clone(), vec![index])),
        }
    }
    out
}

/// Reads of a handle, plus reads of any variable a handle was assigned to, by line number.
fn guard_lines(lines: &[Line], body: &[usize]) -> Vec<usize> {
    let direct: Vec<usize> = body
        .iter()
        .copied()
        .filter(|i| !lines[*i].comment() && HANDLE.is_match(&lines[*i].text))
        .collect();
    let mut aliases = BTreeSet::new();
    for i in &direct {
        for m in ALIAS.finditer(&lines[*i].text) {
            aliases.insert(m.g(1).to_string());
        }
    }
    let mut guards = direct.clone();
    if !aliases.is_empty() {
        let pattern = Re::new(
            &format!(
                r"\b(?:{})\b",
                aliases.into_iter().collect::<Vec<_>>().join("|")
            ),
            pyre::NONE,
        );
        guards.extend(body.iter().copied().filter(|i| {
            !lines[*i].comment() && !direct.contains(i) && pattern.is_match(&lines[*i].text)
        }));
    }
    guards.sort_by_key(|i| lines[*i].number);
    guards
}

/// Functions that are the arming: they read a handle, notice, and can fail.
fn arming_helpers(lines: &[Line]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (name, body) in scopes(lines) {
        if name == "<top>" {
            continue;
        }
        let code: Vec<&Line> = body
            .iter()
            .map(|i| &lines[*i])
            .filter(|l| !l.comment())
            .collect();
        if code.iter().any(|l| HANDLE.is_match(&l.text))
            && code.iter().any(|l| SKIP_NOTICE.is_match(&l.text))
            && code.iter().any(|l| RETURN_1.is_match(&l.text))
        {
            found.insert(name);
        }
    }
    found
}

/// The declines of an armed scope that no guard dominates and that report no failure.
fn unguarded(lines: &[Line]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (name, body) in scopes(lines) {
        let guards = guard_lines(lines, &body);
        if guards.is_empty() {
            continue;
        }
        for &i in &body {
            let line = &lines[i];
            if line.comment() || !SKIP_NOTICE.is_match(&line.text) {
                continue;
            }
            if !line.text.contains("echo") && !line.text.contains("print") {
                continue;
            }
            if guards
                .iter()
                .any(|g| lines[*g].number < line.number && line.ancestry.contains(&lines[*g].block))
            {
                continue;
            }
            let reports = body.iter().map(|o| &lines[*o]).any(|other| {
                other.number > line.number
                    && other.block == line.block
                    && !other.comment()
                    && REPORTS_FAILURE.is_match(&other.text)
            });
            if reports {
                continue;
            }
            out.push((i, name.clone()));
        }
    }
    out.sort_by_key(|(i, _)| lines[*i].number);
    out
}

/// Calls of an arming helper whose status nothing reads.
fn unconsumed(lines: &[Line], helpers: &BTreeSet<String>) -> Vec<(usize, String)> {
    let patterns: Vec<(&String, Re)> = helpers
        .iter()
        .map(|h| {
            (
                h,
                Re::new(&format!(r"(?<![\w-]){}\b", pyre::escape(h)), pyre::NONE),
            )
        })
        .collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.comment() {
            continue;
        }
        for (helper, pattern) in &patterns {
            if !pattern.is_match(&line.text) {
                continue;
            }
            if FUNC.match_(py::strip(&line.text)).is_some() {
                continue;
            }
            if CONSUMED.iter().any(|c| c.is_match(&line.text)) {
                continue;
            }
            if LEG_COMMAND
                .match_(&line.text)
                .is_some_and(|m| m.g(1) == helper.as_str())
            {
                continue;
            }
            out.push((i, helper.to_string()));
        }
    }
    out
}

/// Whether the subtree at `node` names one of `needles` or holds a handle in a string.
fn mentions(tree: &Tree, node: Id, needles: &BTreeSet<String>) -> bool {
    tree.walk(node)
        .into_iter()
        .any(|child| match tree.kind(child) {
            K::Name { id, .. } => needles.contains(id),
            K::Constant(C::Str(s)) => HANDLE.is_match(s),
            K::Attribute { attr, .. } => needles.contains(attr),
            _ => false,
        })
}

/// Names a handle's value flowed into, in `ast.walk`'s order.
fn tainted(tree: &Tree) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for node in tree.walk(tree.root) {
        let (targets, value): (Vec<Id>, Option<Id>) = match tree.kind(node) {
            K::Assign { targets, value } => (targets.clone(), Some(*value)),
            K::AnnAssign { target, value, .. } => (vec![*target], *value),
            K::NamedExpr { target, value } => (vec![*target], Some(*value)),
            _ => continue,
        };
        let Some(value) = value else {
            continue;
        };
        if !mentions(tree, value, &names) {
            continue;
        }
        for target in targets {
            if let Some(name) = tree.name_id(target) {
                names.insert(name.to_string());
            }
        }
    }
    names
}

/// A `print(...)` statement whose text says SKIP.
fn skip_notice(tree: &Tree, statement: Id) -> bool {
    let K::Expr(call) = tree.kind(statement) else {
        return false;
    };
    let K::Call { func, .. } = tree.kind(*call) else {
        return false;
    };
    if tree.name_id(*func) != Some("print") {
        return false;
    }
    tree.walk(*call).into_iter().any(|child| {
        tree.const_str(child)
            .is_some_and(|s| SKIP_NOTICE.is_match(s))
    })
}

/// Python's `bool(value)` of a constant.
fn truthy(value: &C) -> bool {
    match value {
        C::Str(s) => !s.is_empty(),
        C::Int(Some(n)) => *n != 0,
        C::Float(f) => *f != 0.0,
        C::False | C::None => false,
        _ => true,
    }
}

/// Whether a statement after `after` in `body` reports failure: a raise, or a return of a true
/// constant before any other return.
fn reports_failure(tree: &Tree, body: &[Id], after: usize) -> bool {
    for statement in &body[after + 1..] {
        match tree.kind(*statement) {
            K::Raise { .. } => return true,
            K::Return(value) => {
                return value.is_some_and(|v| matches!(tree.kind(v), K::Constant(c) if truthy(c)))
            }
            _ => {}
        }
    }
    false
}

fn walk_python(
    tree: &Tree,
    tainted: &BTreeSet<String>,
    findings: &mut Vec<(u32, String)>,
    body: &[Id],
    guarded: bool,
    scope: &str,
) {
    let mut seen_guard = guarded;
    for (index, statement) in body.iter().enumerate() {
        match tree.kind(*statement) {
            K::If {
                test,
                body: inner,
                orelse,
            } if mentions(tree, *test, tainted) => {
                walk_python(tree, tainted, findings, inner, true, scope);
                walk_python(tree, tainted, findings, orelse, true, scope);
                seen_guard = true;
                continue;
            }
            K::FunctionDef {
                name, body: inner, ..
            } => {
                walk_python(tree, tainted, findings, inner, false, name);
                continue;
            }
            _ => {}
        }
        if !seen_guard && skip_notice(tree, *statement) {
            if !reports_failure(tree, body, index) {
                findings.push((tree.line(*statement), scope.to_string()));
            }
            continue;
        }
        let lists: Vec<&Vec<Id>> = match tree.kind(*statement) {
            K::For { body, orelse, .. }
            | K::While { body, orelse, .. }
            | K::If { body, orelse, .. } => vec![body, orelse],
            K::With { body, .. } | K::ClassDef { body, .. } => vec![body],
            K::Try {
                body,
                orelse,
                finalbody,
                ..
            } => vec![body, orelse, finalbody],
            _ => Vec::new(),
        };
        for inner in lists {
            walk_python(tree, tainted, findings, inner, seen_guard, scope);
        }
    }
}

/// SKIP notices in a Python gate that reads a flag but not on this branch: (line, scope).
fn python_unguarded(source: &str) -> Result<Vec<(u32, String)>, String> {
    if !HANDLE.is_match(source) {
        return Ok(Vec::new());
    }
    let tree = pyparse::parse(source)?;
    let tainted = tainted(&tree);
    let mut findings = Vec::new();
    walk_python(
        &tree,
        &tainted,
        &mut findings,
        tree.body(),
        false,
        "<module>",
    );
    Ok(findings)
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The text of a Python source with every string literal that is not an f-string blanked: what
/// `tokenize` reads as tokens other than STRING, comments included.
fn named_text(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        let at_start = i == 0 || !is_ident(chars[i - 1]);
        let mut prefix = 0;
        if at_start {
            while prefix < 2 && i + prefix < chars.len() && "rRbBuUfF".contains(chars[i + prefix]) {
                prefix += 1;
            }
        }
        let q = i + prefix;
        if at_start && q < chars.len() && (chars[q] == '"' || chars[q] == '\'') {
            let quote = chars[q];
            let fstring = chars[i..q].iter().any(|p| *p == 'f' || *p == 'F');
            let triple = q + 2 < chars.len() && chars[q + 1] == quote && chars[q + 2] == quote;
            let open = if triple { 3 } else { 1 };
            let mut j = q + open;
            while j < chars.len() {
                if chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                if !triple && chars[j] == '\n' {
                    break;
                }
                if chars[j] == quote
                    && (!triple
                        || (j + 2 < chars.len() && chars[j + 1] == quote && chars[j + 2] == quote))
                {
                    j += open;
                    break;
                }
                j += 1;
            }
            let end = j.min(chars.len());
            for ch in &chars[i..end] {
                out.push(if fstring || *ch == '\n' { *ch } else { ' ' });
            }
            i = end;
            continue;
        }
        if is_ident(c) {
            while i < chars.len() && is_ident(chars[i]) {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Handle names a Python source names: code and comments, not literals.
fn python_named(source: &str) -> BTreeSet<String> {
    HANDLE.findall(&named_text(source)).into_iter().collect()
}

/// Whether `ast.dump` of the subtree would carry `environ` or `getenv`.
fn dumps_environ(tree: &Tree, node: Id) -> bool {
    let hit = |s: &str| s.contains("environ") || s.contains("getenv");
    tree.walk(node)
        .into_iter()
        .any(|child| match tree.kind(child) {
            K::Name { id, .. } => hit(id),
            K::Attribute { attr, .. } => hit(attr),
            K::Constant(C::Str(s)) => hit(&py::py_repr_str(s)),
            K::Keyword { arg: Some(arg), .. } => hit(arg),
            K::Arg { name, .. } => hit(name),
            _ => false,
        })
}

/// Flags a Python source reads from the environment.
fn python_env_reads(source: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Ok(tree) = pyparse::parse(source) else {
        return found;
    };
    for node in tree.walk(tree.root) {
        let reached = match tree.kind(node) {
            K::Call { func, .. } => *func,
            K::Subscript { value, .. } => *value,
            _ => continue,
        };
        if !dumps_environ(&tree, reached) {
            continue;
        }
        for child in tree.walk(node) {
            if let Some(s) = tree.const_str(child) {
                found.extend(HANDLE.findall(s));
            }
        }
    }
    found
}

/// What the surface names, reads and arms, and where each read or arming is.
struct Surface {
    named: BTreeSet<String>,
    read: BTreeSet<String>,
    armed: BTreeSet<String>,
    where_: BTreeMap<String, Vec<String>>,
}

/// `PurePath.suffix`.
fn suffix(path: &str) -> &str {
    let name = py::basename(path);
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => &name[at..],
        _ => "",
    }
}

fn surface(corpus: &Corpus, listed: &[String]) -> Surface {
    let mut s = Surface {
        named: BTreeSet::new(),
        read: BTreeSet::new(),
        armed: BTreeSet::new(),
        where_: BTreeMap::new(),
    };
    for rel in listed {
        let Ok(Some(bytes)) = corpus.read(rel) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let text = py::universal_newlines(text);
        let ext = suffix(rel);
        if ext == ".py" {
            s.named.extend(python_named(&text));
            for handle in python_env_reads(&text) {
                s.read.insert(handle.clone());
                s.where_.entry(handle).or_default().push(rel.clone());
            }
            continue;
        }
        for (index, line) in text.split('\n').enumerate() {
            let number = index + 1;
            let stripped = py::lstrip(line);
            let comment = stripped.starts_with('#') || stripped.starts_with("//");
            let handles: BTreeSet<String> = HANDLE.findall(line).into_iter().collect();
            for handle in handles {
                if matches!(ext, ".sh" | ".yml" | ".yaml") {
                    s.named.insert(handle.clone());
                }
                if comment {
                    continue;
                }
                if ext == ".rs" {
                    if line.contains("env::var") || line.contains("environ") {
                        s.read.insert(handle.clone());
                        s.where_
                            .entry(handle)
                            .or_default()
                            .push(format!("{rel}:{number}"));
                    }
                    continue;
                }
                let read = Re::new(&format!(r"\$\{{{handle}[:\-}}]"), pyre::NONE).is_match(line)
                    || Re::new(&format!("{}{handle}{}", r"\$", r"\b"), pyre::NONE).is_match(line);
                let assign = Re::new(
                    &format!("{}{handle}{}", r"(?<![\w$\{])", r"\s*[:=]"),
                    pyre::NONE,
                )
                .is_match(line);
                if read {
                    s.read.insert(handle.clone());
                }
                if assign {
                    s.armed.insert(handle.clone());
                }
                if read || assign {
                    s.where_
                        .entry(handle)
                        .or_default()
                        .push(format!("{rel}:{number}"));
                }
            }
        }
    }
    s
}

/// Paths ordered component by component, as `sorted` orders `Path`s.
fn by_components(paths: &mut [String]) {
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
}

/// The three populations the check reads.
struct Inputs {
    shell: Vec<String>,
    python: Vec<String>,
    listed: Vec<String>,
}

/// The tree's own: the shell scripts and the lane surface in `git ls-files`'s order, the
/// Python gates under `scripts/` in path order, this file left out.
fn tree_inputs(corpus: &Corpus) -> Inputs {
    let files = |dir: &str| -> Vec<String> {
        corpus
            .under(dir)
            .into_iter()
            .filter(|p| corpus.file(p).is_some())
            .collect()
    };
    let mut shell: Vec<String> = files("scripts")
        .into_iter()
        .filter(|p| p.ends_with(".sh"))
        .collect();
    shell.sort();
    let mut python: Vec<String> = files("scripts")
        .into_iter()
        .filter(|p| p.ends_with(".py"))
        .collect();
    by_components(&mut python);
    let mut listed: Vec<String> = ["scripts", ".github", "crates"]
        .iter()
        .flat_map(|dir| files(dir))
        .collect();
    listed.sort();
    Inputs {
        shell,
        python,
        listed,
    }
}

/// A fixture tree's: every file, as the selftest walks its temporary root.
fn fixture_inputs(corpus: &Corpus) -> Inputs {
    let all: Vec<String> = corpus
        .files()
        .iter()
        .map(|f| f.path().to_string())
        .collect();
    let mut shell: Vec<String> = all.iter().filter(|p| p.ends_with(".sh")).cloned().collect();
    by_components(&mut shell);
    let mut python: Vec<String> = all.iter().filter(|p| p.ends_with(".py")).cloned().collect();
    by_components(&mut python);
    let mut listed = all;
    listed.sort();
    Inputs {
        shell,
        python,
        listed,
    }
}

fn first_chars(text: &str, n: usize) -> String {
    py::strip(text).chars().take(n).collect()
}

/// The check over `inputs` of `corpus`: what it prints, and its exit code.
fn check(corpus: &Corpus, inputs: &Inputs, report: &mut Report) -> u8 {
    let mut findings = Vec::new();
    let mut armed_scopes = 0;
    for rel in &inputs.shell {
        let Ok(Some(text)) = corpus.text(rel) else {
            continue;
        };
        let lines = parse(&py::universal_newlines(text));
        for (_, body) in scopes(&lines) {
            if !guard_lines(&lines, &body).is_empty() {
                armed_scopes += 1;
            }
        }
        for (i, scope) in unguarded(&lines) {
            findings.push(format!(
                "{rel}:{}: `{scope}` reads a WZ_..._REQUIRE flag and this decline does not -- with \
                 the flag armed the lane reports pass having run nothing here. Put the flag on THIS \
                 branch, or route the decline through an arming helper. [{}]",
                lines[i].number,
                first_chars(&lines[i].text, 60)
            ));
        }
        let helpers = arming_helpers(&lines);
        for (i, helper) in unconsumed(&lines, &helpers) {
            findings.push(format!(
                "{rel}:{}: `{helper}` returns non-zero when its flag is armed and this call reads no \
                 status, so the arming is lost at the call rather than at the branch. [{}]",
                lines[i].number,
                first_chars(&lines[i].text, 60)
            ));
        }
    }
    for rel in &inputs.python {
        let Ok(Some(text)) = corpus.text(rel) else {
            continue;
        };
        let text = py::universal_newlines(text);
        let found = match python_unguarded(&text) {
            Ok(found) => found,
            Err(err) => {
                findings.push(format!("{rel}: unparseable, so unclassified ({err})"));
                continue;
            }
        };
        if HANDLE.is_match(&text) {
            armed_scopes += 1;
        }
        for (number, scope) in found {
            findings.push(format!(
                "{rel}:{number}: `{scope}` reads a WZ_..._REQUIRE flag from the environment and this \
                 decline is not behind it, so the gate reports green on a machine it never graded."
            ));
        }
    }
    let s = surface(corpus, &inputs.listed);
    let live: BTreeSet<&String> = s.read.union(&s.armed).collect();
    let tally = format!(
        " {} flag(s) armed and {} read, with neither difference non-empty",
        s.armed.len(),
        s.read.len()
    );
    let at = |handle: &str| -> String {
        s.where_
            .get(handle)
            .map(|w| w.iter().take(2).cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    for handle in &s.named {
        if live.contains(handle) {
            continue;
        }
        findings.push(format!(
            "`{handle}` is named on the lane surface and nothing reads or sets it anywhere in this \
             tree. A flag nobody reads arms nothing; either the name is a typo for a live one or the \
             text describes an arming that was never built."
        ));
    }
    for handle in s.armed.difference(&s.read) {
        findings.push(format!(
            "`{handle}` is ARMED and nothing reads it. A job turns it on at {} and no code consults \
             it, so whatever the arming was meant to demand is not demanded anywhere. Read it where \
             the demand belongs, or stop setting it.",
            at(handle)
        ));
    }
    for handle in s.read.difference(&s.armed) {
        findings.push(format!(
            "`{handle}` is READ at {} and no lane script or workflow arms it, so the branch behind \
             it cannot be taken in any job and whatever it guards cannot fail. Arm it where the \
             precondition is genuinely guaranteed, or drop the branch -- a handle nothing can turn \
             on is a verdict nobody can reach.",
            at(handle)
        ));
    }
    if live.is_empty() {
        findings.push(
            "armed-skip: no WZ_..._REQUIRE flag is live anywhere. Every assertion here is about a \
             population and an empty one agrees with everything; if the last arming has genuinely \
             gone, this floor comes down in the same commit that removed it."
                .to_string(),
        );
    }
    if s.armed.is_empty() {
        findings.push(
            "armed-skip: no WZ_..._REQUIRE flag is ARMED anywhere. The two axes above are set \
             differences and an empty minuend agrees with both; same floor, same reason."
                .to_string(),
        );
    }
    if armed_scopes == 0 {
        findings.push(
            "armed-skip: no shell scope reads a WZ_..._REQUIRE flag at all, so the GUARD axis \
             walked nothing. Same floor, same reason."
                .to_string(),
        );
    }
    for finding in &findings {
        report.out(format!("armed-skip FAIL: {finding}"));
    }
    if !findings.is_empty() {
        return 1;
    }
    report.out(format!(
        "armed-skip: OK -- {armed_scopes} armed shell scope(s); every decline reads its flag, \
         every arming-helper call reads its status, and every flag named on the lane surface is \
         live.{tally}."
    ));
    0
}

/// Fixtures the previous implementation swallowed, and the controls that must pass.
const FIXTURES: &[(&str, &str, bool)] = &[
    (
        "c1ce.sh",
        r#"lane_two_declines() {
    if [[ ! -f "$oracle" ]]; then
        if [[ -n "${WZ_FIX_REQUIRE:-}" ]]; then
            echo "  FAIL required" >&2
            return 1
        fi
        echo "  Lane SKIP (no oracle)"
        return 0
    fi
    if [[ ! -f "$examples" ]]; then
        echo "  Lane SKIP (no examples)"
        return 0
    fi
    return 0
}
"#,
        false,
    ),
    (
        "helper.sh",
        r#"_fix_unavailable() {
    if [[ -n "${WZ_FIX_REQUIRE:-}" ]]; then
        echo "  FAIL required" >&2
        return 1
    fi
    echo "  Lane SKIP ($1)"
    return 0
}

lane_bare_call() {
    if [[ ! -f "$oracle" ]]; then
        _fix_unavailable "no oracle"
        return 0
    fi
    return 0
}
"#,
        false,
    ),
    (
        "ledger.sh",
        r#"_fix_unavailable() {
    if [[ -n "${WZ_FIX_REQUIRE:-}" ]]; then
        echo "  FAIL required" >&2
        return 1
    fi
    echo "  Lane SKIP ($1)"
    return 0
}

lane_ledger() {
    _runci_legs_open X || return 1
    if [[ ! -f "$oracle" ]]; then
        _runci_leg oracle --after build -- _fix_unavailable "no oracle"
    fi
    _runci_legs_close
}
"#,
        true,
    ),
    (
        "ledger_wrapped.sh",
        r#"_fix_unavailable() {
    if [[ -n "${WZ_FIX_REQUIRE:-}" ]]; then
        echo "  FAIL required" >&2
        return 1
    fi
    echo "  Lane SKIP ($1)"
    return 0
}

lane_ledger_wrapped() {
    _runci_legs_open X || return 1
    if [[ ! -f "$oracle" ]]; then
        _runci_leg oracle -- note_then _fix_unavailable "no oracle"
    fi
    _runci_legs_close
}
"#,
        false,
    ),
    (
        "pygate.py",
        r#"import os


def main():
    required = os.environ.get("WZ_FIX_REQUIRE", "") not in ("", "0")
    if not os.path.isfile("/oracle"):
        if required:
            print("gate FAIL: required but absent")
            return 1
        print("gate SKIP: no oracle")
        return 0
    if not os.path.isfile("/examples"):
        print("gate SKIP: no examples")
        return 0
    return 0
"#,
        false,
    ),
    (
        "pygate_good.py",
        r#"import os


def main():
    required = os.environ.get("WZ_FIX_REQUIRE", "") not in ("", "0")
    if not os.path.isfile("/oracle"):
        if required:
            print("gate FAIL: required but absent")
            return 1
        print("gate SKIP: no oracle")
        return 0
    if not os.path.isfile("/examples"):
        if required:
            print("gate FAIL: required but absent")
            return 1
        print("gate SKIP: no examples")
        return 0
    return 0
"#,
        true,
    ),
    (
        "good.sh",
        r#"_fix_unavailable() {
    if [[ -n "${WZ_FIX_REQUIRE:-}" ]]; then
        echo "  FAIL required" >&2
        return 1
    fi
    echo "  Lane SKIP ($1)"
    return 0
}

lane_alias_guard() {
    local need=0
    [[ "${WZ_FIX_REQUIRE:-0}" == "1" ]] \
        && need=1
    if [[ ! -f "$oracle" ]]; then
        if [[ "$need" == "1" ]]; then
            echo "  FAIL required" >&2
            return 1
        fi
        echo "  Lane SKIP (no oracle)"
        return 0
    fi
    if [[ ! -f "$examples" ]]; then
        _fix_unavailable "no examples" || return 1
    fi
    return 0
}
"#,
        true,
    ),
];

const BASE_WORKFLOW: (&str, &str) = (
    ".github/workflows/base.yml",
    "jobs:\n  lane:\n    env:\n      WZ_FIX_REQUIRE: 1\n",
);

const LIB_READ: &str =
    "pub fn f() {\n    let _ = std::env::var(\"WZ_UNARMED_REQUIRE\").is_ok();\n}\n";
const LIB_PAIRED: &str =
    "pub fn f() {\n    let _ = std::env::var(\"WZ_PAIRED_REQUIRE\").is_ok();\n}\n";

/// A case's files over the base: (path, text).
type Files = &'static [(&'static str, &'static str)];

/// Cases whose subject is a set difference: the base plus these files.
const SURFACE_FIXTURES: &[(&str, Files, bool)] = &[
    (
        "armed-and-never-read",
        &[(
            ".github/workflows/extra.yml",
            "jobs:\n  lane:\n    env:\n      WZ_UNREAD_REQUIRE: 1\n",
        )],
        false,
    ),
    (
        "read-and-never-armed",
        &[("crates/x/src/lib.rs", LIB_READ)],
        false,
    ),
    (
        "read-and-armed-is-fine",
        &[
            (
                ".github/workflows/extra.yml",
                "jobs:\n  lane:\n    env:\n      WZ_PAIRED_REQUIRE: 1\n",
            ),
            ("crates/x/src/lib.rs", LIB_PAIRED),
        ],
        true,
    ),
];

/// A selftest case: its name, its fixture tree, and whether it must pass.
type Case = (String, Vec<(String, String)>, bool);

/// Every selftest case, in name order, each over the base (the arming workflow and the control).
fn cases() -> Vec<Case> {
    let good = FIXTURES
        .iter()
        .find(|(name, _, _)| *name == "good.sh")
        .expect("the control fixture")
        .1;
    let mut out: Vec<Case> = Vec::new();
    let mut add = |name: &str, files: &[(&str, &str)], want: bool| {
        let mut tree: BTreeMap<String, String> = BTreeMap::new();
        tree.insert(BASE_WORKFLOW.0.into(), BASE_WORKFLOW.1.into());
        tree.insert("good.sh".into(), good.into());
        for (path, body) in files {
            tree.insert(path.to_string(), body.to_string());
        }
        out.push((name.to_string(), tree.into_iter().collect(), want));
    };
    for (name, body, want) in FIXTURES {
        add(name, &[(name, body)], *want);
    }
    for (name, files, want) in SURFACE_FIXTURES {
        add(name, files, *want);
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// One case's check: its exit code and what it printed.
fn run_case(files: &[(String, String)]) -> (u8, Report) {
    let corpus = Corpus::in_memory(files.iter().map(|(p, b)| (p.as_str(), b.as_str())));
    let mut report = Report::default();
    let rc = check(&corpus, &fixture_inputs(&corpus), &mut report);
    (rc, report)
}

/// The gate.
pub struct ArmedSkipGuard;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("walk this tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive the fixtures"),
])
.description("R2247 (no register item) -- an arming flag has to be read on EVERY branch\nthat declines to run.\n\nCloses item 598 of the unregistered register, which lives outside this\nrepository -- which is why the citation above reads \"no register item\", the\nsame position `armed_oracle_census.py` records for 562 and\n`cdylib_soname_gate.py` for 521. The item is named in full here, which is what\na reader grepping for it will find.\n\n## The failure this ends\n\nA lane that needs a machine-local oracle SKIPs when the oracle is absent, and a\n`WZ_..._REQUIRE` flag turns that skip into a failure on the job that PROVISIONS\nit. That is the tree's standing answer to \"a population of zero reports green\".\n\nThe flag is read at one branch, and lanes decline at several. Layer C1ce had two\ndeclines and consulted `WZ_C1CE_REQUIRE` at the first: with the flag armed and\nthe examples clone moved away, the lane printed `pass (0s)` and `run-ci: all\nrequired layers pass`, having compiled nothing. Layer Q was the same shape at\nscale -- thirteen declines, two of which consulted `WZ_Q_REQUIRE`, under a job\nwhose own comment says \"any footprint SKIP here is a provisioning regression\".\n\nSo the flag existing is not the property anybody wanted. The property is that\nevery decline is behind it, and nothing measured that.\n\n## Why this is a different gate from `armed_oracle_census.py`\n\nThat file walks the armings run-ci.sh SETS -- `WZ_..._REQUIRE=1 cargo ...` --\nand asks what the machine must already have. This one walks the armings a lane\nREADS. The two populations are disjoint by construction, which is exactly why\nthe census was green across every round C1ce was broken.\n\n## What is derived, and what would be an escape hatch\n\nThe population is derived twice over and there is no exemption table:\n\n  * GUARD -- every tracked `scripts/**.sh`, parsed into scopes (a function, or\n    the file's top level). A scope that reads a handle is ARMED; in an armed\n    scope every SKIP notice must have the handle read on a path that DOMINATES\n    it (the same block, or an enclosing one, lexically earlier). A read through\n    a variable the handle was assigned to counts -- `lint_required` and\n    `m_required` are that shape and they are real guards.\n\n  * GUARD, Python -- the same question of `scripts/lib/*.py`, over the AST\n    rather than the text. Two gates read a flag from `os.environ` and decline\n    in Python, and a rule that only walked shell would have said \"no finding\"\n    about a language it never opened. Both were measured correct on the day\n    this was written; that is a fact about today, and the reason to walk them\n    is that nothing was keeping it true.\n\n  * CONSUME -- the tree's answer to a lane with many declines is a helper\n    (`_z_unavailable`, `_q_unavailable`), which moves the SKIP text out of the\n    lane and would move it out of the GUARD population with it. A helper whose\n    non-zero return nobody reads is the same hole one level up, so every call to\n    an arming helper must consume its status: a `||`/`&&` list, an `if`/`while`\n    condition, a `!`, or a following `return $?`.\n\n  * LIVE -- a `WZ_..._REQUIRE` NAMED on the lane surface must be read or set\n    somewhere in the tree. `run-ci.sh` claimed a WZ_C1BC_REQUIRE=1 prefix turned\n    a skip into a failure; no such name is read anywhere, and the paragraph is\n    about C1ce's neighbour C1cc. A flag nobody reads arms nothing, and prose is\n    where that is invisible.\n\nPython sources are on the LIVE axis's naming side too, minus their string\nliterals -- tokenized, not regexed. That distinction is structural rather than\nan exemption: `armed_oracle_census.py` carries WZ_X_REQUIRE and WZ_NEW_REQUIRE\ninside a docstring and a selftest fixture, which are names of nothing on\npurpose, while a typo in a `#` comment is a claim like any other.\n\n⚠ Those three flag names are deliberately NOT written as code spans here.\nR2253 (open-debt item 601) removed the `hypothetical` kind from\n`wz-verify prose_named_identifier_gate`, which had been the way a nonexistent name\nkept a code span: a span holding one identifier asserts the identifier exists,\nso a sentence ABOUT a name's absence spells it in plain text.\n\nAn empty population FAILs. Every assertion here is about a set, an empty set\nagrees with everything, and if the last armed lane genuinely goes then this\nfloor comes down in the commit that removed it.\n");

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ArmedSkipGuard;

impl Gate for ArmedSkipGuard {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify armed_skip_guard")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(e.to_string()),
        };
        let mut report = Report::default();
        report.code = check(corpus, &tree_inputs(corpus), &mut report);
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        for (name, files, want_pass) in cases() {
            let (rc, out) = run_case(&files);
            report.stdout.push_str(&out.stdout);
            let ok = (rc == 0) == want_pass;
            report.out(format!(
                "armed-skip selftest {name}: rc={rc} want={} {}",
                if want_pass { "pass" } else { "fail" },
                if ok { "ok" } else { "WRONG" }
            ));
            if !ok {
                report.code = 1;
            }
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("check") == args.flag("selftest") {
            return CLI
                .error(prog, "pass exactly one of --check / --selftest")
                .into();
        }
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
        assert_eq!(super::GATE.name(), "armed_skip_guard");
    }

    fn case(name: &str) -> (u8, Report, bool) {
        let (_, files, want) = cases()
            .into_iter()
            .find(|(n, _, _)| n == name)
            .expect("a named case");
        let (rc, report) = run_case(&files);
        (rc, report, want)
    }

    fn judged(name: &str) {
        let (rc, report, want) = case(name);
        assert_eq!(rc == 0, want, "{name}: {}", report.stdout);
    }

    #[test]
    fn armed_skip_guard_refuses_the_second_decline_without_the_flag() {
        judged("c1ce.sh");
        let (_, report, _) = case("c1ce.sh");
        assert!(
            report
                .stdout
                .contains("c1ce.sh:11: `lane_two_declines` reads a WZ_..._REQUIRE flag"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn armed_skip_guard_refuses_a_helper_call_whose_status_is_lost() {
        judged("helper.sh");
        let (_, report, _) = case("helper.sh");
        assert!(
            report
                .stdout
                .contains("`_fix_unavailable` returns non-zero"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn armed_skip_guard_reads_a_helper_that_is_the_command_of_a_leg() {
        judged("ledger.sh");
        judged("ledger_wrapped.sh");
        let (_, report, _) = case("ledger_wrapped.sh");
        assert!(
            report
                .stdout
                .contains("ledger_wrapped.sh:13: `_fix_unavailable` returns non-zero"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn armed_skip_guard_refuses_a_python_decline_outside_the_flag() {
        judged("pygate.py");
        let (_, report, _) = case("pygate.py");
        assert!(
            report
                .stdout
                .contains("pygate.py:13: `main` reads a WZ_..._REQUIRE flag from the environment"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn armed_skip_guard_passes_the_python_control() {
        judged("pygate_good.py");
    }

    #[test]
    fn armed_skip_guard_passes_the_shell_control() {
        judged("good.sh");
        let (_, report, _) = case("good.sh");
        assert!(
            report.stdout.starts_with("armed-skip: OK -- "),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn armed_skip_guard_refuses_a_flag_armed_and_never_read() {
        judged("armed-and-never-read");
    }

    #[test]
    fn armed_skip_guard_refuses_a_flag_read_and_never_armed() {
        judged("read-and-never-armed");
    }

    #[test]
    fn armed_skip_guard_passes_a_flag_read_and_armed() {
        judged("read-and-armed-is-fine");
    }

    #[test]
    fn armed_skip_guard_selftest_runs_every_case_in_name_order() {
        let names: Vec<String> = cases().into_iter().map(|(n, _, _)| n).collect();
        assert_eq!(
            names,
            [
                "armed-and-never-read",
                "c1ce.sh",
                "good.sh",
                "helper.sh",
                "ledger.sh",
                "ledger_wrapped.sh",
                "pygate.py",
                "pygate_good.py",
                "read-and-armed-is-fine",
                "read-and-never-armed"
            ]
        );
    }

    #[test]
    fn armed_skip_guard_names_code_and_comments_and_not_literals() {
        let named = python_named(
            "x = 1  # WZ_A_REQUIRE\ny = \"WZ_B_REQUIRE\"\nz = f\"WZ_C_REQUIRE\"\nWZ_D_REQUIRE = 2\n",
        );
        let got: Vec<&str> = named.iter().map(String::as_str).collect();
        assert_eq!(got, ["WZ_A_REQUIRE", "WZ_C_REQUIRE", "WZ_D_REQUIRE"]);
    }

    #[test]
    fn armed_skip_guard_reads_only_environment_reads() {
        let reads = python_env_reads(
            "import os\na = os.environ.get(\"WZ_A_REQUIRE\")\nb = os.getenv(\"WZ_B_REQUIRE\")\nprint(\"WZ_C_REQUIRE\")\nd = os.environ[\"WZ_D_REQUIRE\"]\n",
        );
        let got: Vec<&str> = reads.iter().map(String::as_str).collect();
        assert_eq!(got, ["WZ_A_REQUIRE", "WZ_B_REQUIRE", "WZ_D_REQUIRE"]);
    }

    #[test]
    fn armed_skip_guard_folds_continued_lines() {
        assert_eq!(
            units("a \\\n  b\nc\n"),
            [
                (1, "a  b".to_string()),
                (3, "c".to_string()),
                (4, String::new())
            ]
        );
    }

    #[test]
    fn armed_skip_guard_refuses_neither_or_both_modes() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [
            vec![],
            vec!["--check".to_string(), "--selftest".to_string()],
        ] {
            let out = GATE.main(&cx, &argv);
            assert_eq!(out.code, 2);
            assert_eq!(
                out.stderr,
                "usage: wz-verify armed_skip_guard [-h] [--check] [--selftest]\nwz-verify armed_skip_guard: error: pass exactly one of --check / --selftest\n"
            );
        }
    }
}
