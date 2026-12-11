// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! What a build of a package as another package's dependency compiles of a Rust source
//! (`scripts/lib/lane_graph.py`'s `rust_scan`): the text without the items `#[cfg(test)]`
//! keeps out of every build but the package's own tests, the `mod` declarations on each side,
//! and the string literals, which name the files a source includes or reads.
//!
//! The text is read as rustc tokenizes it as far as this needs: comments (nested block comments
//! too), strings, raw strings, character literals and lifetimes are units, so no brace or `#` in
//! one of them is read as code. Of the identifiers only those the reading below spells are kept
//! (`tokens`), which keeps the Python reader's work per file small. An item is test-only when its `cfg` is `test` or an `all(..)`
//! with `test` as one argument. An attribute inside a macro's tokens is never read: a macro
//! defined here expands in its caller, where `test` may hold.

use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Punct,
    Ident,
    Str,
}

#[derive(Clone, Copy, Debug)]
struct Tok<'t> {
    kind: Kind,
    value: &'t str,
    start: usize,
}

impl Tok<'_> {
    fn is(&self, kind: Kind, value: &str) -> bool {
        self.kind == kind && self.value == value
    }

    fn opens(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.value, "(" | "{" | "[")
    }

    fn closes(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.value, ")" | "}" | "]")
    }
}

/// `Needs`: what a `cfg` asks of a package's features: sets of them, one of which must be on
/// whole. One empty set asks nothing.
pub type Needs = Vec<Vec<String>>;

fn no_needs() -> Needs {
    vec![vec![]]
}

/// What one source holds for a build that is not its package's test build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RustScan {
    /// sha256 of the text without its test-only items; none when it has none
    pub free: Option<String>,
    /// `(name, #[path] literal)` of each `mod name;` that is a test-only item
    pub test_mods: Vec<TestMod>,
    /// the name of each `mod name;` outside the test-only items
    pub mods: Vec<String>,
    /// the string literals outside the test-only items
    pub kept_strings: Vec<String>,
    /// every string literal
    pub strings: Vec<String>,
    /// the tree path of each `data("..")` and `data_dir("..")` call, which names a file the test
    /// reads at run time from the tree's root (`wz_codegen_build::data`)
    pub data: Vec<String>,
    /// those outside the test-only items
    pub kept_data: Vec<String>,
    /// whether nothing the text declares reaches past its module and its descendants
    /// ([`private_module`]): a change of it moves only what that module's tests compile
    pub private: bool,
    /// whether every module the text loads is found where its name says ([`plain_mods`])
    pub plain_mods: bool,
    /// what the `#![cfg]` of the text asks of its package's features ([`module_cfgs`])
    pub own_cfg: Needs,
    /// (name, what its `#[cfg]` asks) of each `mod name;`, in order
    pub mod_cfgs: Vec<(String, Needs)>,
}

/// After the opening quote at `pos`: the end of the string (after its closing quote), or none
/// when it is not closed.
pub(crate) fn string_end(bytes: &[u8], pos: usize) -> Option<usize> {
    let mut i = pos;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some(i + 1),
            b'\\' if i + 1 >= bytes.len() => return None,
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    None
}

/// The end of the character literal whose quote is at `q`, or none when the quote opens a
/// lifetime or a label.
fn char_end(text: &str, q: usize) -> Option<usize> {
    let rest = &text[q + 1..];
    let b = rest.as_bytes();
    let close = |at: usize| (b.get(at) == Some(&b'\'')).then_some(q + 2 + at);
    if b.first() == Some(&b'\\') {
        if b.get(1) == Some(&b'x')
            && b.len() > 3
            && b[2].is_ascii_hexdigit()
            && b[3].is_ascii_hexdigit()
        {
            if let Some(end) = close(4) {
                return Some(end);
            }
        }
        if b.get(1) == Some(&b'u') && b.get(2) == Some(&b'{') {
            let mut i = 3;
            while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                i += 1;
            }
            if b.get(i) == Some(&b'}') {
                if let Some(end) = close(i + 1) {
                    return Some(end);
                }
            }
        }
        let c = rest[1..].chars().next()?;
        if c == '\n' {
            return None;
        }
        return close(1 + c.len_utf8());
    }
    let c = rest.chars().next()?;
    if matches!(c, '\'' | '\\' | '\n') {
        return None;
    }
    close(c.len_utf8())
}

/// The words a test-only `cfg`, a `#[path]` and a `mod` declaration are made of; every other
/// identifier is read only where it names a macro.
const KEEP: [&str; 8] = [
    "cfg",
    "test",
    "all",
    "pub",
    "path",
    "macro_rules",
    "data",
    "data_dir",
];

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn word_end(bytes: &[u8], from: usize) -> usize {
    let mut j = from;
    while j < bytes.len() && ident_byte(bytes[j]) {
        j += 1;
    }
    j
}

fn skip_space(bytes: &[u8], from: usize) -> usize {
    let mut j = from;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    j
}

/// At a raw string's prefix (`r`, `br`, `cr`): the index of its opening quote and the number
/// of its `#`s.
fn raw_open(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    let mut k = match (bytes[pos], bytes.get(pos + 1)) {
        (b'r', _) => pos + 1,
        (b'b' | b'c', Some(b'r')) => pos + 2,
        _ => return None,
    };
    let from = k;
    while bytes.get(k) == Some(&b'#') {
        k += 1;
    }
    (bytes.get(k) == Some(&b'"')).then_some((k, k - from))
}

/// Pushes the string whose body starts at `body`, after its opening quote; its end.
fn push_string<'t>(text: &'t str, out: &mut Vec<Tok<'t>>, start: usize, body: usize) -> usize {
    let n = text.len();
    let end = string_end(text.as_bytes(), body);
    out.push(Tok {
        kind: Kind::Str,
        value: &text[body..end.map_or(n, |e| e - 1)],
        start,
    });
    end.unwrap_or(n)
}

/// The tokens this module reads: punctuation, string literals, and the identifiers `KEEP` names
/// (every identifier when `all`), a `mod` with the name after it, and a name a `!` follows.
/// Comments, character literals, lifetimes and every other identifier are passed over.
fn tokens(text: &str, all: bool) -> Vec<Tok<'_>> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out = vec![];
    let mut pos = 0;
    while pos < n {
        let b = bytes[pos];
        let fresh = pos == 0 || !ident_byte(bytes[pos - 1]);
        if b == b'/' && bytes.get(pos + 1) == Some(&b'/') {
            pos = text[pos..].find('\n').map_or(n, |i| pos + i);
        } else if b == b'/' && bytes.get(pos + 1) == Some(&b'*') {
            let mut depth = 1;
            pos += 2;
            while depth > 0 {
                let mut i = pos;
                while i + 1 < n
                    && !(bytes[i] == b'/' && bytes[i + 1] == b'*')
                    && !(bytes[i] == b'*' && bytes[i + 1] == b'/')
                {
                    i += 1;
                }
                if i + 1 >= n {
                    pos = n;
                    break;
                }
                depth += if bytes[i] == b'/' { 1 } else { -1 };
                pos = i + 2;
            }
        } else if b == b'"' {
            pos = push_string(text, &mut out, pos, pos + 1);
        } else if b == b'\'' {
            pos = char_end(text, pos).unwrap_or(pos + 1);
        } else if fresh && matches!(b, b'b' | b'c') && bytes.get(pos + 1) == Some(&b'"') {
            pos = push_string(text, &mut out, pos, pos + 2);
        } else if let Some((quote, hashes)) = raw_open(bytes, pos).filter(|_| fresh) {
            let close = format!("\"{}", "#".repeat(hashes));
            let found = text[quote + 1..].find(&close).map(|i| quote + 1 + i);
            out.push(Tok {
                kind: Kind::Str,
                value: &text[quote + 1..found.unwrap_or(n)],
                start: pos,
            });
            pos = found.map_or(n, |e| e + close.len());
        } else if fresh && b == b'b' && bytes.get(pos + 1) == Some(&b'\'') {
            pos = char_end(text, pos + 1).unwrap_or(pos + 1);
        } else if fresh && ident_start(b) {
            let j = word_end(bytes, pos + 1);
            let word = &text[pos..j];
            pos = j;
            if word == "mod" {
                out.push(Tok {
                    kind: Kind::Ident,
                    value: word,
                    start: j - 3,
                });
                let k = skip_space(bytes, j);
                if k < n && ident_start(bytes[k]) {
                    let e = word_end(bytes, k + 1);
                    out.push(Tok {
                        kind: Kind::Ident,
                        value: &text[k..e],
                        start: k,
                    });
                    pos = e;
                }
            } else if all || KEEP.contains(&word) || bytes.get(skip_space(bytes, j)) == Some(&b'!')
            {
                out.push(Tok {
                    kind: Kind::Ident,
                    value: word,
                    start: j - word.len(),
                });
            }
        } else if b"{}()[];,#!".contains(&b) {
            out.push(Tok {
                kind: Kind::Punct,
                value: &text[pos..pos + 1],
                start: pos,
            });
            pos += 1;
        } else {
            pos += 1;
        }
    }
    out
}

/// The index of the bracket that closes the one at `i`.
fn matching(toks: &[Tok], i: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (j, t) in toks.iter().enumerate().skip(i) {
        if t.opens() {
            depth += 1;
        } else if t.closes() {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}

fn only_test(arg: &[Tok]) -> bool {
    arg.len() == 1 && arg[0].is(Kind::Ident, "test")
}

/// Whether a `cfg` predicate holds only where `test` does.
fn test_only(pred: &[Tok]) -> bool {
    if only_test(pred) {
        return true;
    }
    let last = pred.len().saturating_sub(1);
    if pred.len() < 3
        || !pred[0].is(Kind::Ident, "all")
        || !pred[1].is(Kind::Punct, "(")
        || !pred[last].is(Kind::Punct, ")")
    {
        return false;
    }
    let mut depth = 0i32;
    let mut start = 2;
    let mut found = false;
    for (j, t) in pred.iter().enumerate().take(last).skip(2) {
        if t.opens() {
            depth += 1;
        } else if t.closes() {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        } else if depth == 0 && t.is(Kind::Punct, ",") {
            found |= only_test(&pred[start..j]);
            start = j + 1;
        }
    }
    found || only_test(&pred[start..last])
}

/// The name of the module an item declares without a body (`pub(crate) mod name;`).
fn mod_decl(words: &[Tok]) -> Option<String> {
    let mut k = 0;
    if words.first().is_some_and(|t| t.is(Kind::Ident, "pub")) {
        k = 1;
        if words.get(1).is_some_and(|t| t.is(Kind::Punct, "(")) {
            k = matching(words, 1)? + 1;
        }
    }
    (words.len() == k + 3
        && words[k].is(Kind::Ident, "mod")
        && words[k + 1].kind == Kind::Ident
        && words[k + 2].is(Kind::Punct, ";"))
    .then(|| words[k + 1].value.to_string())
}

/// A test-only `mod name;`: its name and its `#[path]` literal.
pub type TestMod = (String, Option<String>);

/// The test-only item the attribute at `i` opens: (the index after it, the offset its text ends
/// at, the module it declares without a body with its `#[path]`). An item ends at a `;` or
/// `,` outside its brackets, at the `}` that closes its first brace, or before a bracket it did
/// not open, which is never past its end; an item that does not end there is not stripped.
fn test_item(toks: &[Tok], i: usize) -> Option<(usize, usize, Option<TestMod>)> {
    let n = toks.len();
    if !(i + 3 < n
        && toks[i + 1].is(Kind::Punct, "[")
        && toks[i + 2].is(Kind::Ident, "cfg")
        && toks[i + 3].is(Kind::Punct, "("))
    {
        return None;
    }
    let close = matching(toks, i + 3)?;
    if close + 1 >= n || !toks[close + 1].is(Kind::Punct, "]") || !test_only(&toks[i + 4..close]) {
        return None;
    }
    let mut j = close + 2;
    let mut path = None;
    while j + 1 < n && toks[j].is(Kind::Punct, "#") && toks[j + 1].is(Kind::Punct, "[") {
        let end = matching(toks, j + 1)?;
        if end == j + 4 && toks[j + 2].is(Kind::Ident, "path") && toks[j + 3].kind == Kind::Str {
            path = Some(toks[j + 3].value.to_string());
        }
        j = end + 1;
    }
    let start = j;
    let mut depth = 0;
    let done = |next: usize, end: usize| {
        let decl = mod_decl(&toks[start..next]).map(|name| (name, path.clone()));
        Some((next, end, decl))
    };
    while j < n {
        let t = toks[j];
        let after = t.start + t.value.len();
        if t.opens() {
            depth += 1;
        } else if t.closes() {
            if depth == 0 {
                return done(j, t.start);
            }
            depth -= 1;
            if depth == 0 && t.value == "}" {
                return done(j + 1, after);
            }
        } else if depth == 0 && t.is(Kind::Punct, ";") {
            return done(j + 1, after);
        } else if depth == 0 && t.is(Kind::Punct, ",") {
            return done(j, t.start);
        }
        j += 1;
    }
    None
}

/// The text without its test-only items (none when it has none), and what [`RustScan`] lists.
fn scan_parts(text: &str) -> (Option<String>, RustScan) {
    let toks = tokens(text, false);
    let mut gone = vec![false; toks.len()];
    let mut spans: Vec<(usize, usize)> = vec![];
    let mut scan = RustScan::default();
    let mut stack: Vec<bool> = vec![];
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if t.opens() {
            let invoked =
                i >= 2 && toks[i - 1].is(Kind::Punct, "!") && toks[i - 2].kind == Kind::Ident;
            let defined = i >= 3
                && toks[i - 1].kind == Kind::Ident
                && toks[i - 2].is(Kind::Punct, "!")
                && toks[i - 3].is(Kind::Ident, "macro_rules");
            stack.push(invoked || defined);
        } else if t.closes() {
            stack.pop();
        } else if t.is(Kind::Punct, "#") && !stack.iter().any(|m| *m) {
            if let Some((next, end, decl)) = test_item(&toks, i) {
                spans.push((t.start, end));
                for g in &mut gone[i..next] {
                    *g = true;
                }
                scan.test_mods.extend(decl);
                i = next;
                continue;
            }
        }
        i += 1;
    }
    for (k, t) in toks.iter().enumerate() {
        if t.kind == Kind::Str {
            scan.strings.push(t.value.to_string());
            if !gone[k] {
                scan.kept_strings.push(t.value.to_string());
            }
        }
        if !gone[k]
            && t.is(Kind::Ident, "mod")
            && toks.get(k + 1).is_some_and(|w| w.kind == Kind::Ident)
            && toks.get(k + 2).is_some_and(|w| w.is(Kind::Punct, ";"))
        {
            scan.mods.push(toks[k + 1].value.to_string());
        }
        if t.kind == Kind::Ident
            && matches!(t.value, "data" | "data_dir")
            && toks.get(k + 1).is_some_and(|w| w.is(Kind::Punct, "("))
            && toks.get(k + 2).is_some_and(|w| w.kind == Kind::Str)
            && toks.get(k + 3).is_some_and(|w| w.is(Kind::Punct, ")"))
            && !text[..t.start].trim_end().ends_with('.')
        {
            scan.data.push(toks[k + 2].value.to_string());
            if !gone[k] {
                scan.kept_data.push(toks[k + 2].value.to_string());
            }
        }
    }
    if spans.is_empty() {
        return (None, scan);
    }
    let mut kept = String::with_capacity(text.len());
    let mut at = 0;
    for (s, e) in spans {
        kept.push_str(&text[at..s]);
        at = e;
    }
    kept.push_str(&text[at..]);
    (Some(kept), scan)
}

/// `_REACHING_WORDS`: words whose item reaches past its module whatever its place: a visible
/// item, an implementation (method resolution and trait coherence read every one of the crate),
/// an exported macro or one a `mod` carries out of its module, an external crate or block, an
/// assembly item.
const REACHING_WORDS: [&str; 6] = [
    "pub",
    "impl",
    "macro_export",
    "macro_use",
    "extern",
    "global_asm",
];

/// `_LOCAL_ATTRIBUTES`: the attributes whose item stays in its module. Any other (a proc-macro
/// attribute, `no_mangle`, `export_name`, `used`, `cfg_attr`, which may carry any) may reach past
/// it.
const LOCAL_ATTRIBUTES: [&str; 16] = [
    "test",
    "ignore",
    "should_panic",
    "cfg",
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "doc",
    "inline",
    "cold",
    "track_caller",
    "must_use",
    "path",
    "derive",
];

/// `_STD_DERIVES`: the derives of the standard library, each implementing its trait for the type
/// it marks alone.
const STD_DERIVES: [&str; 9] = [
    "Debug",
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Hash",
    "Default",
];

/// `_private_module`: whether nothing a Rust module's text declares reaches past the module and
/// its descendants, by Rust's privacy rule: no word of [`REACHING_WORDS`], every attribute one of
/// [`LOCAL_ATTRIBUTES`] (a `derive` of [`STD_DERIVES`] only), and no macro invoked where an item
/// stands (at the top of the text or of an inline `mod`), whose expansion may declare anything; a
/// `macro_rules!` definition reaches only the text after it and the module's children.
pub fn private_module(text: &str) -> bool {
    let toks = tokens(text, true);
    // Per open bracket: whether it is an inline module's body.
    let mut stack: Vec<bool> = vec![];
    for (i, t) in toks.iter().enumerate() {
        if t.kind == Kind::Ident && REACHING_WORDS.contains(&t.value) {
            return false;
        }
        if t.opens() {
            stack.push(
                t.value == "{"
                    && i >= 2
                    && toks[i - 1].kind == Kind::Ident
                    && toks[i - 2].is(Kind::Ident, "mod"),
            );
        } else if t.closes() {
            stack.pop();
        } else if t.is(Kind::Punct, "#") {
            let at = if toks.get(i + 1).is_some_and(|n| n.is(Kind::Punct, "!")) {
                i + 2
            } else {
                i + 1
            };
            if toks.get(at).is_some_and(|n| n.is(Kind::Punct, "[")) {
                let inner = match matching(&toks, at) {
                    Some(close) => &toks[at + 1..close],
                    None => &toks[at + 1..],
                };
                let name = inner
                    .iter()
                    .take_while(|w| w.kind == Kind::Ident)
                    .map(|w| w.value)
                    .collect::<Vec<_>>()
                    .join("::");
                if !LOCAL_ATTRIBUTES.contains(&name.as_str()) {
                    return false;
                }
                if name == "derive"
                    && !inner
                        .iter()
                        .skip(1)
                        .filter(|w| w.kind == Kind::Ident)
                        .all(|w| STD_DERIVES.contains(&w.value))
                {
                    return false;
                }
            }
        } else if t.is(Kind::Punct, "!")
            && i >= 1
            && toks[i - 1].kind == Kind::Ident
            && stack.iter().all(|m| *m)
            && toks[i - 1].value != "macro_rules"
        {
            return false;
        }
    }
    true
}

/// `_plain_mods`: whether the modules a Rust text loads are its `mod name;` items at its top,
/// each found where its name says: no `mod name;` inside a bracket (an inline module's is found
/// under that module's name), no `#[path]` or `#[macro_use]`, and no macro invoked where an item
/// stands, whose expansion may declare a module.
pub fn plain_mods(text: &str) -> bool {
    let toks = tokens(text, true);
    // Per open bracket: whether it is an inline module's body.
    let mut stack: Vec<bool> = vec![];
    for (i, t) in toks.iter().enumerate() {
        if t.opens() {
            stack.push(
                t.value == "{"
                    && i >= 2
                    && toks[i - 1].kind == Kind::Ident
                    && toks[i - 2].is(Kind::Ident, "mod"),
            );
        } else if t.closes() {
            stack.pop();
        } else if t.is(Kind::Ident, "mod")
            && !stack.is_empty()
            && toks.get(i + 1).is_some_and(|n| n.kind == Kind::Ident)
            && toks.get(i + 2).is_some_and(|n| n.is(Kind::Punct, ";"))
        {
            return false;
        } else if t.is(Kind::Punct, "#") {
            let at = if toks.get(i + 1).is_some_and(|n| n.is(Kind::Punct, "!")) {
                i + 2
            } else {
                i + 1
            };
            if toks.get(at).is_some_and(|n| n.is(Kind::Punct, "["))
                && toks.get(at + 1).is_some_and(|n| {
                    n.kind == Kind::Ident && matches!(n.value, "path" | "macro_use")
                })
            {
                return false;
            }
        } else if t.is(Kind::Punct, "!")
            && i >= 1
            && toks[i - 1].kind == Kind::Ident
            && stack.iter().all(|m| *m)
            && toks[i - 1].value != "macro_rules"
        {
            return false;
        }
    }
    true
}

/// `_NEEDS_MOST`: a `cfg` that comes to more sets of features than this is read as asking nothing.
const NEEDS_MOST: usize = 64;

/// `_all_needs`: what every one of `parts` asks together.
fn all_needs(parts: &[Needs]) -> Needs {
    let mut out: BTreeSet<Vec<String>> = BTreeSet::from([vec![]]);
    for part in parts {
        let mut next = BTreeSet::new();
        for a in &out {
            for b in part {
                let both: BTreeSet<&String> = a.iter().chain(b).collect();
                next.insert(both.into_iter().cloned().collect());
            }
        }
        out = next;
        if out.len() > NEEDS_MOST {
            return no_needs();
        }
    }
    out.into_iter().collect()
}

/// `_cfg_needs`: what a `cfg` predicate asks of the features: `feature = ".."`, and `all` and
/// `any` of what this reads. Any other predicate (`not`, `test`, a target's) asks nothing, since
/// it holds in some build whatever the features.
fn cfg_needs(pred: &[Tok]) -> Needs {
    if pred.len() == 2 && pred[0].is(Kind::Ident, "feature") && pred[1].kind == Kind::Str {
        return vec![vec![pred[1].value.to_string()]];
    }
    let last = pred.len().saturating_sub(1);
    if pred.len() < 3
        || pred[0].kind != Kind::Ident
        || !matches!(pred[0].value, "all" | "any")
        || !pred[1].is(Kind::Punct, "(")
        || matching(pred, 1) != Some(last)
    {
        return no_needs();
    }
    let mut parts: Vec<Needs> = vec![];
    let mut depth = 0i32;
    let mut start = 2;
    for (j, t) in pred.iter().enumerate().skip(2) {
        if j == last || (depth == 0 && t.is(Kind::Punct, ",")) {
            if j > start {
                parts.push(cfg_needs(&pred[start..j]));
            }
            start = j + 1;
        } else if t.opens() {
            depth += 1;
        } else if t.closes() {
            depth -= 1;
        }
    }
    if pred[0].value == "all" {
        return all_needs(&parts);
    }
    let any: BTreeSet<Vec<String>> = parts.into_iter().flatten().collect();
    any.into_iter().collect()
}

/// `_module_cfgs`: (what the `#![cfg]`s at the top of a Rust text ask of its package's features,
/// the name of each `mod name;` and what the `#[cfg]`s on it ask). A `mod` inside a bracket (an
/// inline module's, a macro's) asks nothing here, and neither does one with a `#[path]`, whose
/// file its name does not say.
fn module_cfgs(text: &str) -> (Needs, Vec<(String, Needs)>) {
    let toks = tokens(text, true);
    let is = |at: usize, kind: Kind, value: &str| toks.get(at).is_some_and(|t| t.is(kind, value));
    let mut own: Vec<Needs> = vec![];
    let mut mods: Vec<(String, Needs)> = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if t.opens() {
            depth += 1;
        } else if t.closes() {
            depth -= 1;
        } else if t.is(Kind::Punct, "#") {
            let mut asked: Vec<Needs> = vec![];
            let mut placed = false;
            let mut j = i;
            while is(j, Kind::Punct, "#") {
                let inner = is(j + 1, Kind::Punct, "!");
                let at = if inner { j + 2 } else { j + 1 };
                if !is(at, Kind::Punct, "[") {
                    break;
                }
                let Some(close) = matching(&toks, at) else {
                    break;
                };
                if is(at + 1, Kind::Ident, "cfg")
                    && at + 2 < close
                    && is(at + 2, Kind::Punct, "(")
                    && matching(&toks, at + 2) == Some(close - 1)
                {
                    let needs = cfg_needs(&toks[at + 3..close - 1]);
                    if !inner {
                        asked.push(needs);
                    } else if depth == 0 {
                        own.push(needs);
                    }
                }
                placed |= is(at + 1, Kind::Ident, "path");
                j = close + 1;
            }
            let end = (j..toks.len().min(j + 12)).find(|&k| is(k, Kind::Punct, ";"));
            if let Some((end, name)) = end.and_then(|e| Some((e, mod_decl(&toks[j..=e])?))) {
                let needs = if depth == 0 && !placed {
                    all_needs(&asked)
                } else {
                    no_needs()
                };
                mods.push((name, needs));
                j = end + 1;
            }
            i = j.max(i + 1);
            continue;
        } else if t.is(Kind::Ident, "mod")
            && toks.get(i + 1).is_some_and(|w| w.kind == Kind::Ident)
            && is(i + 2, Kind::Punct, ";")
        {
            mods.push((toks[i + 1].value.to_string(), no_needs()));
        }
        i += 1;
    }
    (all_needs(&own), mods)
}

/// The text without its test-only items; none when it has none.
pub fn without_test_items(text: &str) -> Option<String> {
    scan_parts(text).0
}

/// What `text` holds for a build that is not its package's test build.
pub fn rust_scan(text: &str) -> RustScan {
    let (kept, mut scan) = scan_parts(text);
    scan.free = kept.map(|k| crate::digest::hex(&Sha256::digest(k.as_bytes())));
    scan.private = private_module(text);
    scan.plain_mods = plain_mods(text);
    (scan.own_cfg, scan.mod_cfgs) = module_cfgs(text);
    scan
}

#[cfg(test)]
mod tests;
