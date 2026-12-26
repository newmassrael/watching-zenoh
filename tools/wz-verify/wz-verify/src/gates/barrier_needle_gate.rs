// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `barrier-needle`: an e2e barrier must not wait on a string that no producer in the tree can
//! print.
//!
//! The gate Layer C0s of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! barrier_needle_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. Exit codes: 0 green, 1 a finding,
//! 2 the gate cannot see its subject (and a command line other than `--check` or `--selftest`).
//!
//! # The rule
//!
//! An end-to-end barrier must not wait on a string no producer in the tree can print. The needles
//! are every argument handed to `wait_for_substring` and to any wrapper that forwards one of its
//! own parameters into it, derived to a fixed point, read as a literal, a `format!` template or an
//! identifier resolved to a `const` or `let` in the same file, or to each element of the table a
//! loop over it walks; any other argument is unreadable and a finding. The producers are the
//! string literals of the non-test `crates/*/src/**` code of every crate that is not test support,
//! of the tracked C sources and the vendored zenoh-pico tree, and the C probes embedded in tests,
//! each read as a template whose placeholders print one token. A needle that is no substring of
//! what some template can print is a finding. The crates of the zenoh
//! family print upstream's words, so the search leaves them out and a barrier on a node of that API
//! names its line there by a `barrier-producer` declaration.
//!
//! A wrapper or a `const` a test file imports from another file of its package is read under the
//! name it is imported by, as one of its own is.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's: the tracked files of the tree (a staged addition included), in
//!    git's order, where the script asks `git ls-files --cached --others --exclude-standard`
//!    and so also reads an untracked file no ignore rule names. The vendored zenoh-pico tree is
//!    the submodule's own HEAD (`Corpus::submodule`), where the script walks its directory on the disk
//!    (`rglob`), so a build product or an edit not committed in the submodule is read there and not
//!    here.
//! 2. The sources a needle reader reads are taken in git's order, batch by batch of the fixed
//!    point; the script takes the first batch in a `set`'s order, which follows the process's hash
//!    seed. Only the order of the FAIL lines can differ, never a count.
//! 3. When every three-character run a needle shares with the templates is held by more than
//!    `CAND_MAX` of them, the one run searched is the least common, ties broken by the run's text;
//!    the script breaks that tie in a `set`'s order.
//! 4. Offsets are bytes. The literal-blanked view blanks a literal's character to as many spaces
//!    as its UTF-8 bytes, so an offset of one view is the same place in the other, as the
//!    script's character offsets are; every count of characters back from an offset (the 12 and
//!    80 read before a call) is taken on the literal view, whose characters are the script's.
//!    The one count in bytes is the fns' attribute window, read by the `silent_skip_gate` port's
//!    `fn_table` (its difference 1): an attribute more than about 600 bytes above its `fn` is
//!    not read here; this gate reads no attribute of a fn.
//! 5. A tree the corpus cannot read is refused (exit 1) with one line naming the reason, where
//!    the script ends in a traceback.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use wz_corpus::py::{self, py_repr_str};
use wz_corpus::pyre::{self, Re, NONE};
use wz_corpus::shapes::UseDecl;
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::crossimpl_corpus::unescape_rust_string;
use crate::gates::rust_comments::strip_comments;
use crate::gates::silent_skip_gate::{fn_table, innermost, match_close, FnItem};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the checkout of vendor/zenoh-pico"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const BASE_WAIT: &str = "wait_for_substring";
/// A placeholder prints one token this long, at most.
const VALUE_MAX: usize = 80;
/// Characters a needle must take from literal text when the whole tree is searched.
const MIN_SEARCH_LITERAL: usize = 4;
/// The same, for a template a human named for that needle.
const MIN_LITERAL: usize = 2;
/// A template with less literal text says nothing about any needle.
const MIN_PRODUCER_LITERAL: usize = 8;
/// Stop searching once a template accounts for this many.
const STRONG: usize = 4;
/// A three-character run held by more templates than this says nothing.
const CAND_MAX: usize = 400;
/// Needles resting on fewer literal characters are counted.
const WEAK_BELOW: usize = 4;

const C_EXT: [&str; 5] = [".c", ".h", ".cpp", ".hpp", ".inc"];

/// The foreign programs a `barrier-origin` may name, and the tokens that show a file names one.
const FOREIGN_KINDS: [(&str, &[&str]); 4] = [
    ("zenohd", &["zenohd"]),
    ("zenoh-c", &["zenoh_c", "zenoh-c", "libzenohc"]),
    (
        "zenoh-ext",
        &["zenoh_ext", "zenoh-ext", "z_view_size", "z_member"],
    ),
    ("test-payload", &[]),
];

/// The calls that carry a value the test chose out of the test.
const SINKS: [&str; 11] = [
    "arg",
    "args",
    "env",
    "envs",
    "write_all",
    "write",
    "put",
    "publish",
    "send",
    "push",
    "reply",
];

fn re(pattern: &str) -> Re {
    Re::new(pattern, NONE)
}

static RUST_PH: LazyLock<Re> = LazyLock::new(|| re(r"\{[^{}]*\}"));
static C_PH: LazyLock<Re> = LazyLock::new(|| {
    re(r"%[-+ #0]*(?:\d+|\*)?(?:\.(?:\d+|\*))?(?:hh|h|ll|l|z|j|t|L)?[diouxXeEfFgGaAcspn]")
});
static ORIGIN: LazyLock<Re> = LazyLock::new(|| {
    re(concat!(
        r#"//\s*barrier-origin:\s*([a-z-]+)\s+"((?:[^"\\]|\\.)*)""#,
        r"(?:\s*--\s*`([^`]+)`\s*@\s*`([^`]+)`)?"
    ))
});
static PRODUCER: LazyLock<Re> = LazyLock::new(|| {
    re(r#"//\s*barrier-producer:\s*(\S+)\s*@\s*"((?:[^"\\]|\\.)*)"\s+for\s+"((?:[^"\\]|\\.)*)""#)
});
static PART_STR: LazyLock<Re> = LazyLock::new(|| re(r#"^(?:LogPart::)?Str\(\s*(b?r#*"|")"#));
/// An attribute that makes its item exist only in a test build.
const CFG_TEST: &str = r"#\[\s*cfg\s*\(\s*(?:test|all\s*\(\s*test\s*(?:,[^\]]*?)?\))\s*\)\s*\]";
static TEST_ITEM: LazyLock<Re> = LazyLock::new(|| re(CFG_TEST));
static TEST_MOD_FILE: LazyLock<Re> =
    LazyLock::new(|| re(&format!(r"{CFG_TEST}\s*(?:pub\s+)?mod\s+(\w+)\s*;")));
static PRINTF_IN_SCRIPT: LazyLock<Re> = LazyLock::new(|| {
    re(concat!(
        r"\b(?:printf|fprintf|puts|fputs|snprintf)\s*\(\s*",
        r#"(?:[A-Za-z_][A-Za-z0-9_]*\s*,\s*)?"((?:[^"\\]|\\.)*)""#
    ))
});
static CONST_RE: LazyLock<Re> = LazyLock::new(|| {
    re(r"\b(?:const|static)\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*&(?:'static\s+)?str\s*=\s*")
});
static USE_AS: LazyLock<Re> = LazyLock::new(|| re(r"\buse\s+[\w:]*?(\w+)\s+as\s+(\w+)\s*;"));
static CALL_NAME: LazyLock<Re> = LazyLock::new(|| re(r"([A-Za-z_][A-Za-z0-9_]*)\s*!?\s*$"));
static FN_BEFORE: LazyLock<Re> = LazyLock::new(|| re(r"fn\s+$"));
static LEADING_REF: LazyLock<Re> = LazyLock::new(|| re(r"^&+\s*(?:mut\s+)?"));
static CONVERSION: LazyLock<Re> =
    LazyLock::new(|| re(r"\.(?:to_string|to_owned|as_str|as_ref|into|clone)\(\)$"));
static IDENT_ONLY: LazyLock<Re> = LazyLock::new(|| re(r"[A-Za-z_][A-Za-z0-9_]*"));
/// A needle read off a field of a value (`engine.run.dialled`): the last name is the field.
static FIELD_READ: LazyLock<Re> = LazyLock::new(|| {
    re(r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*\.([A-Za-z_][A-Za-z0-9_]*)")
});
static STRING_LIT: LazyLock<Re> = LazyLock::new(|| re(r#""(?:[^"\\]|\\.)*""#));
static CALLED: LazyLock<Re> = LazyLock::new(|| re(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\("));
static MUT_PREFIX: LazyLock<Re> = LazyLock::new(|| re(r"^mut\s+"));
static PARAM_MUT: LazyLock<Re> = LazyLock::new(|| re(r"^(?:mut\s+)"));
static BARE_TABLE: LazyLock<Re> = LazyLock::new(|| re(r"&?\s*([A-Za-z_][A-Za-z0-9_]*)"));
/// The type written after a binding's `:`, an array's length read as part of it (`[&str; 2]`,
/// `[[&str; 2]; 3]`), so the `;` inside it ends nothing.
const BOUND_TYPE: &str = r"(?:[^=;\[]|\[(?:[^\[\]]|\[[^\[\]]*\])*\])+";

/// The patterns built from a name, compiled once per run: [`run`] lets them go, since each keeps
/// its search caches for as long as it lives and a tree has thousands of names.
static BUILT: LazyLock<Mutex<HashMap<String, Arc<Re>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn built(pattern: String) -> Arc<Re> {
    let mut memo = BUILT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(
        memo.entry(pattern)
            .or_insert_with_key(|pattern| Arc::new(re(pattern))),
    )
}

/// `\b<name>\s*\(`: a call of `name` (or its definition).
fn call_of(name: &str) -> Arc<Re> {
    built(format!(r"\b{}\s*\(", pyre::escape(name)))
}

/// `pattern.finditer(text, pos, endpos)` of a pattern that never matches empty.
fn finditer_in<'t>(pattern: &Re, text: &'t str, pos: usize, endpos: usize) -> Vec<pyre::Caps<'t>> {
    let mut out = Vec::new();
    let mut at = pos;
    while at <= endpos.min(text.len()) {
        let Some(m) = pattern.search_in(text, at, endpos) else {
            break;
        };
        at = if m.end() > m.start() {
            m.end()
        } else {
            m.end() + 1
        };
        out.push(m);
    }
    out
}

/// `re.split` of a pattern with no group.
fn split(pattern: &Re, text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut from = 0;
    for m in pattern.finditer(text) {
        parts.push(text[from..m.start()].to_string());
        from = m.end();
    }
    parts.push(text[from..].to_string());
    parts
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The nearest character boundary at or after `at`.
fn boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// `text[a..b]`, each end moved to the next character boundary.
fn cut(text: &str, a: usize, b: usize) -> &str {
    let b = boundary(text, b);
    let a = boundary(text, a.min(b));
    &text[a..b]
}

/// The byte offset `n` characters before `at`, not before `lo`.
fn back_chars(text: &str, at: usize, n: usize, lo: usize) -> usize {
    let mut i = boundary(text, at);
    for _ in 0..n {
        if i <= lo {
            break;
        }
        i -= 1;
        while i > lo && !text.is_char_boundary(i) {
            i -= 1;
        }
    }
    i.max(lo)
}

/// The character starting at byte `i`, and its length.
fn char_at(text: &str, i: usize) -> Option<(char, usize)> {
    text.get(i..)?.chars().next().map(|c| (c, c.len_utf8()))
}

/// The character before byte `i`.
fn char_before(text: &str, i: usize) -> Option<char> {
    text.get(..i)?.chars().next_back()
}

/// One string literal of comment-stripped text: its span, its body as written, and whether it
/// is raw.
#[derive(Clone, Debug)]
struct Lit {
    start: usize,
    end: usize,
    content: String,
    raw: bool,
}

/// Every string literal of comment-stripped text.
fn string_literals(text: &str) -> Vec<Lit> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        if c == b'\'' {
            let first = char_at(text, i + 1);
            let second = first.and_then(|(_, len)| char_at(text, i + 1 + len));
            if let (Some((c1, _)), Some((c2, _))) = (first, second) {
                if c1 == '\\' || c2 == '\'' {
                    let mut j = i + 1;
                    while j < n {
                        if bytes[j] == b'\\' {
                            j += 1;
                            j += char_at(text, j).map_or(1, |(_, len)| len);
                            continue;
                        }
                        if bytes[j] == b'\'' {
                            j += 1;
                            break;
                        }
                        j += char_at(text, j).map_or(1, |(_, len)| len);
                    }
                    i = j;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if (c == b'b' || c == b'r')
            && char_before(text, i).is_none_or(|p| !(py::is_alnum(p) || p == '_'))
        {
            let mut k = i;
            if bytes[k] == b'b' {
                k += 1;
            }
            if k < n && bytes[k] == b'r' {
                k += 1;
                let hashes_from = k;
                while k < n && bytes[k] == b'#' {
                    k += 1;
                }
                if k < n && bytes[k] == b'"' {
                    let close = format!("\"{}", &text[hashes_from..k]);
                    let body = k + 1;
                    let e = text[body..].find(&close).map_or(n, |at| body + at);
                    out.push(Lit {
                        start: i,
                        end: e + close.len(),
                        content: text[body..e].to_string(),
                        raw: true,
                    });
                    i = e + close.len();
                    continue;
                }
            }
        }
        if c == b'"' {
            let mut j = i + 1;
            while j < n {
                if bytes[j] == b'\\' {
                    j += 1;
                    j += char_at(text, j).map_or(1, |(_, len)| len);
                    continue;
                }
                if bytes[j] == b'"' {
                    break;
                }
                j += 1;
            }
            let body_end = j.min(n);
            out.push(Lit {
                start: i,
                end: j + 1,
                content: text[i + 1..body_end].to_string(),
                raw: false,
            });
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn value_of(content: &str, raw: bool) -> String {
    if raw {
        content.to_string()
    } else {
        unescape_rust_string(content)
    }
}

/// The template of every array literal of `lit` that holds a `Str(..)` part: (start, template).
fn part_array_templates(lit: &str) -> Vec<(usize, String)> {
    let mut in_string: HashMap<usize, (usize, String)> = HashMap::new();
    for s in string_literals(lit) {
        in_string.insert(s.start, (s.end, value_of(&s.content, s.raw)));
    }
    let bytes = lit.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if let Some((end, _)) = in_string.get(&i) {
            i = *end;
            continue;
        }
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        let (mut depth, mut j, mut start) = (0i64, i + 1, i + 1);
        let mut elements = Vec::new();
        while j < n {
            if let Some((end, _)) = in_string.get(&j) {
                j = *end;
                continue;
            }
            match bytes[j] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                b',' if depth == 0 => {
                    elements.push((start, j));
                    start = j + 1;
                }
                _ => {}
            }
            j += 1;
        }
        if j >= n {
            break;
        }
        if !py::strip(&lit[start..j]).is_empty() {
            elements.push((start, j));
        }
        let parts: Vec<(usize, &str)> = elements
            .iter()
            .map(|&(a, b)| {
                let piece = &lit[a..b];
                (a + piece.len() - py::lstrip(piece).len(), py::strip(piece))
            })
            .collect();
        if parts
            .iter()
            .any(|(_, text)| PART_STR.match_(text).is_some())
        {
            let mut template = String::new();
            for (offset, text) in &parts {
                let mut literal = None;
                if PART_STR.match_(text).is_some() {
                    let mut head = offset + text.find('(').unwrap_or(0) + 1;
                    while let Some((c, len)) = char_at(lit, head) {
                        if !py::is_space(c) {
                            break;
                        }
                        head += len;
                    }
                    if let Some((end, value)) = in_string.get(&head) {
                        let close_to = (offset + text.len()).min(n);
                        if *end <= close_to && py::strip(&lit[*end..close_to]) == ")" {
                            literal = Some(value.clone());
                        }
                    }
                }
                match literal {
                    Some(value) => template.push_str(&value.replace('{', "{{").replace('}', "}}")),
                    None => template.push_str("{}"),
                }
            }
            out.push((i, template));
        }
        i += 1;
    }
    out
}

fn rust_segments(text: &str) -> Vec<String> {
    let text = text.replace("{{", "\x01").replace("}}", "\x02");
    split(&RUST_PH, &text)
        .into_iter()
        .map(|p| p.replace('\x01', "{").replace('\x02', "}"))
        .collect()
}

fn c_segments(text: &str) -> Vec<String> {
    let text = text.replace("%%", "\x01");
    split(&C_PH, &text)
        .into_iter()
        .map(|p| p.replace('\x01', "%"))
        .collect()
}

/// A bit per position of a template, as wide as it needs.
#[derive(Clone, PartialEq, Eq)]
struct Bits(Vec<u64>);

impl Bits {
    fn zero(width: usize) -> Bits {
        Bits(vec![0; width / 64 + 1])
    }

    fn ones_through(width: usize, last: usize) -> Bits {
        let mut bits = Bits::zero(width);
        for k in 0..=last {
            bits.set(k);
        }
        bits
    }

    fn set(&mut self, k: usize) {
        self.0[k / 64] |= 1 << (k % 64);
    }

    fn or(&self, other: &Bits) -> Bits {
        Bits(self.0.iter().zip(&other.0).map(|(a, b)| a | b).collect())
    }

    fn and(&self, other: &Bits) -> Bits {
        Bits(self.0.iter().zip(&other.0).map(|(a, b)| a & b).collect())
    }

    fn shl1(&self) -> Bits {
        let mut out = vec![0; self.0.len()];
        let mut carry = 0;
        for (k, word) in self.0.iter().enumerate() {
            out[k] = (word << 1) | carry;
            carry = word >> 63;
        }
        Bits(out)
    }

    fn any(&self) -> bool {
        self.0.iter().any(|w| *w != 0)
    }
}

/// `coverage_exact`, capped at `STRONG`, by a bit-parallel NFA over the template.
fn coverage(needle: &str, segs: &[String], spaces: bool) -> usize {
    if chars(needle) > VALUE_MAX {
        return coverage_exact(needle, segs, spaces).min(STRONG);
    }
    let width: usize = segs.iter().map(|s| s.chars().count()).sum::<usize>() + segs.len() + 1;
    let mut lit_mask: HashMap<char, Bits> = HashMap::new();
    let mut v_mask = Bits::zero(width);
    let mut pos = 0;
    for (k, seg) in segs.iter().enumerate() {
        for c in seg.chars() {
            lit_mask
                .entry(c)
                .or_insert_with(|| Bits::zero(width))
                .set(pos);
            pos += 1;
        }
        if k + 1 < segs.len() {
            v_mask.set(pos);
            pos += 1;
        }
    }
    let closure = |x: Bits| {
        let mut x = x;
        loop {
            let y = x.or(&x.and(&v_mask).shl1());
            if y == x {
                return x;
            }
            x = y;
        }
    };
    let zero = Bits::zero(width);
    let mut layers = vec![zero.clone(); STRONG + 1];
    layers[0] = closure(Bits::ones_through(width, pos));
    for ch in needle.chars() {
        let lit = lit_mask.get(&ch).unwrap_or(&zero);
        let vv = if spaces || !py::is_space(ch) {
            &v_mask
        } else {
            &zero
        };
        let mut next = vec![zero.clone(); STRONG + 1];
        for (k, layer) in layers.iter().enumerate() {
            let up = (k + 1).min(STRONG);
            next[up] = next[up].or(&layer.and(lit).shl1());
            next[k] = next[k].or(&layer.and(vv));
        }
        layers = next.into_iter().map(&closure).collect();
        if !layers.iter().any(Bits::any) {
            return 0;
        }
    }
    (0..=STRONG).rev().find(|&k| layers[k].any()).unwrap_or(0)
}

/// Most characters of `needle` a template can account for from its own literal text, each
/// placeholder printing one token of at most `VALUE_MAX` non-space characters, or 0 when it cannot
/// print the needle at all.
fn coverage_exact(needle: &str, segs: &[String], spaces: bool) -> usize {
    // (is a placeholder, the literal character)
    let mut items: Vec<(bool, char)> = Vec::new();
    for (k, seg) in segs.iter().enumerate() {
        items.extend(seg.chars().map(|c| (false, c)));
        if k + 1 < segs.len() {
            items.push((true, '\0'));
        }
    }
    let last = items.len();
    let closure = |states: BTreeMap<(usize, usize), usize>| {
        let mut out = states.clone();
        let mut todo: Vec<(usize, usize)> = states.keys().copied().collect();
        while let Some((idx, cnt)) = todo.pop() {
            if idx < last && items[idx].0 {
                let next = (idx + 1, 0);
                let here = out[&(idx, cnt)];
                if out.get(&next).is_none_or(|v| *v < here) {
                    out.insert(next, here);
                    todo.push(next);
                }
            }
        }
        out
    };
    let mut cur = closure((0..=last).map(|i| ((i, 0), 0)).collect());
    for ch in needle.chars() {
        let mut next: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (&(idx, cnt), &lit) in &cur {
            if idx >= last {
                continue;
            }
            let (placeholder, c) = items[idx];
            if !placeholder {
                if c == ch && next.get(&(idx + 1, 0)).is_none_or(|v| *v < lit + 1) {
                    next.insert((idx + 1, 0), lit + 1);
                }
            } else if (spaces || !py::is_space(ch))
                && cnt < VALUE_MAX
                && next.get(&(idx, cnt + 1)).is_none_or(|v| *v < lit)
            {
                next.insert((idx, cnt + 1), lit);
            }
        }
        cur = closure(next);
        if cur.is_empty() {
            return 0;
        }
    }
    cur.values().copied().max().unwrap_or(0)
}

/// What the tree's own binaries can print: every literal as plain text, and the templates with
/// a placeholder indexed by their three-character runs.
#[derive(Default)]
struct Producers {
    blob_parts: Vec<String>,
    templates: Vec<(String, Vec<String>)>,
    index: HashMap<String, Vec<usize>>,
    count: BTreeMap<String, usize>,
    blob: std::cell::OnceCell<String>,
}

/// How a needle is covered: (`plain` or `template`, the literal characters it rests on).
type Cover = (&'static str, usize);

fn grams(s: &str) -> Vec<String> {
    let cs: Vec<char> = s.chars().collect();
    (0..cs.len().saturating_sub(2))
        .map(|i| cs[i..i + 3].iter().collect())
        .collect()
}

impl Producers {
    fn add(&mut self, origin: &str, kind: &str, segs: Vec<String>) {
        *self.count.entry(kind.to_string()).or_default() += 1;
        self.blob_parts.extend(segs.iter().cloned());
        if segs.len() > 1
            && segs.iter().map(|s| s.chars().count()).sum::<usize>() >= MIN_PRODUCER_LITERAL
        {
            let ti = self.templates.len();
            let mut seen = HashSet::new();
            for s in &segs {
                for g in grams(s) {
                    if seen.insert(g.clone()) {
                        self.index.entry(g).or_default().push(ti);
                    }
                }
            }
            self.templates.push((origin.to_string(), segs));
        }
    }

    fn blob(&self) -> &str {
        self.blob.get_or_init(|| self.blob_parts.join("\x00"))
    }

    fn cover(&self, needle: &str) -> Option<Cover> {
        if self.blob().contains(needle) {
            return Some(("plain", chars(needle)));
        }
        let mut shared: Vec<String> = grams(needle)
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|g| self.index.contains_key(g))
            .collect();
        shared.sort_by_key(|g| self.index[g].len());
        let mut usable: Vec<&String> = shared
            .iter()
            .filter(|g| self.index[*g].len() <= CAND_MAX)
            .collect();
        if usable.is_empty() {
            usable = shared.iter().take(1).collect();
        }
        let mut seen = HashSet::new();
        let mut best = 0;
        for g in usable {
            for &ti in &self.index[g] {
                if !seen.insert(ti) {
                    continue;
                }
                best = best.max(coverage(needle, &self.templates[ti].1, false));
            }
            if best >= STRONG {
                break;
            }
        }
        if best >= MIN_SEARCH_LITERAL.min(chars(needle)) && best > 0 {
            return Some(("template", best));
        }
        None
    }
}

/// The two views of one file: its text with comments removed, and the same with every
/// literal's body blanked. A blanked character becomes as many spaces as its UTF-8 bytes, so an
/// offset of one view is the same place in the other, as the script's character offsets are.
struct Views {
    lit: String,
    code: String,
}

fn views(raw: &str) -> Views {
    let lit = strip_comments(raw, false);
    let blanked = strip_comments(raw, true);
    let mut code = String::with_capacity(lit.len());
    let mut theirs = blanked.chars();
    for c in lit.chars() {
        match theirs.next() {
            Some(b) if b != c => code.extend(std::iter::repeat_n(' ', c.len_utf8())),
            _ => code.push(c),
        }
    }
    Views { lit, code }
}

fn crate_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > 1 && parts[0] == "crates" {
        parts[1].to_string()
    } else {
        parts[0].to_string()
    }
}

/// The scope a fn or const defined in `path` is named in: an integration-test file (or a file of a
/// merged test executable) is its own, every other file is its package's.
fn scope_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() == 4 && parts[0] == "crates" && parts[2] == "tests" && parts[3].ends_with(".rs")
    {
        return format!("{}|{path}", parts[1]);
    }
    if parts.len() == 6
        && parts[0] == "crates"
        && parts[2] == "tests"
        && parts[4] == "files"
        && parts[5].ends_with(".rs")
        && parts[5] != "mod.rs"
    {
        return format!("{}|{path}", parts[1]);
    }
    crate_of(path)
}

/// What a test file imports from another test file, which the package's scope does not hold.
struct Import {
    /// The scope of the file it is declared in.
    scope: String,
    /// The item and the name the file calls it by; none where the whole module is open to it.
    item: Option<(String, String)>,
}

impl Import {
    /// The names the importing file calls `item` of `scope` by.
    fn called(&self, scope: &str, item: &str) -> Option<String> {
        if self.scope != scope {
            return None;
        }
        match &self.item {
            None => Some(item.to_string()),
            Some((of, bound)) => (of == item).then(|| bound.clone()),
        }
    }

    /// Where the item the importing file calls `name` is declared.
    fn declared(&self, name: &str) -> Option<FnKey> {
        let item = match &self.item {
            None => name,
            Some((of, bound)) if bound == name => of,
            Some(_) => return None,
        };
        Some((self.scope.clone(), item.to_string()))
    }
}

/// What the test file at `path` imports from the other test files of `corpus`.
fn imports_of(corpus: &Corpus, path: &str) -> Vec<Import> {
    let own = scope_of(path);
    if !own.contains('|') {
        return Vec::new();
    }
    let Some(shapes) = corpus.file(path).and_then(|f| f.shapes().ok()) else {
        return Vec::new();
    };
    let import = |used: &UseDecl| {
        let (file, taken) = corpus.opened_module(path, &used.path)?;
        let scope = scope_of(&file);
        if scope == own || !scope.contains('|') {
            return None;
        }
        let item = match (&used.path[taken..], &used.bind) {
            ([], _) => None,
            ([item], Some(bound)) => Some((item.clone(), bound.clone())),
            _ => return None,
        };
        Some(Import { scope, item })
    };
    shapes
        .uses
        .iter()
        .filter(|used| used.inline.is_empty())
        .filter_map(import)
        .collect()
}

fn is_test_support(krate: &str) -> bool {
    krate == "wz-integration-tests" || krate.ends_with("test-support") || krate.ends_with("-tests")
}

/// The crates that print upstream zenoh's words as their own (the drop-in of its API). What they
/// print says nothing of a needle meant for a program of wz, so the search leaves them out; a
/// `barrier-producer` declaration may name one, for a barrier on a program built over them.
fn is_family(krate: &str) -> bool {
    krate == "wz-zenoh" || krate.starts_with("wz-zenoh-")
}

fn not_a_producer(krate: &str) -> bool {
    is_test_support(krate) || is_family(krate)
}

/// Spans of the items under a test-only cfg (a `mod`, a fn, an impl).
fn test_spans(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut spans = Vec::new();
    for m in TEST_ITEM.finditer(code) {
        let (mut i, mut paren) = (m.end(), 0i64);
        while i < bytes.len() {
            match bytes[i] {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' | b';' if paren == 0 => break,
                _ => {}
            }
            i += 1;
        }
        if i >= bytes.len() {
            continue;
        }
        if bytes[i] == b'{' {
            let close = match_close(code, i, b'{', b'}').filter(|c| *c > 0);
            spans.push((m.start(), close.unwrap_or(code.len())));
        } else {
            spans.push((m.start(), i));
        }
    }
    spans
}

/// The files a `#[cfg(test)] mod name;` declaration of `path` points at.
fn test_module_files(path: &str, code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let parent = py::dirname(path);
    let name_of = path.rsplit('/').next().unwrap_or(path);
    let stem = match name_of.rfind('.') {
        Some(i) if i > 0 => &name_of[..i],
        _ => name_of,
    };
    for m in TEST_MOD_FILE.finditer(code) {
        let name = m.g(1);
        out.insert(py::join(&parent, &format!("{name}.rs")));
        out.insert(py::join(&py::join(&parent, name), "mod.rs"));
        out.insert(py::join(&py::join(&parent, stem), &format!("{name}.rs")));
    }
    out
}

fn ends_with_c(path: &str) -> bool {
    C_EXT.iter().any(|ext| path.ends_with(ext))
}

/// Whether `offset` lies in one of the spans.
fn inside(spans: &[(usize, usize)], offset: usize) -> bool {
    spans.iter().any(|&(a, b)| (a..b).contains(&offset))
}

/// `(start, end)` of each argument of a call, split on the blanked view.
fn arg_spans(code: &str, open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i64, open + 1);
    for (i, c) in code.bytes().enumerate().take(close).skip(open + 1) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if !py::strip(cut(code, start, close)).is_empty() {
        out.push((start, close));
    }
    out
}

/// The arguments of a call, cut from the literal view.
fn call_args(code: &str, lit: &str, open: usize, close: usize) -> Vec<String> {
    arg_spans(code, open, close)
        .into_iter()
        .map(|(a, b)| py::strip(cut(lit, a, b)).to_string())
        .collect()
}

/// (name, open parenthesis) of every call or macro whose parentheses hold `p`, innermost
/// first, not looking before `lo`.
fn enclosing_calls(code: &str, lit: &str, lo: usize, p: usize) -> Vec<(Option<String>, usize)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i64;
    for i in (lo..p.min(bytes.len())).rev() {
        match bytes[i] {
            b')' | b']' | b'}' => depth += 1,
            c @ (b'(' | b'[' | b'{') => {
                if depth > 0 {
                    depth -= 1;
                } else if c == b'(' {
                    let from = back_chars(lit, i, 80, lo);
                    let name = CALL_NAME
                        .search(cut(code, from, i))
                        .map(|m| m.g(1).to_string());
                    out.push((name, i));
                }
            }
            _ => {}
        }
    }
    out
}

/// One barrier: the file and line of the call, the fn it calls and the needle expression.
#[derive(Clone, Debug)]
struct Site {
    path: String,
    line: usize,
    fn_name: String,
    expr: String,
}

/// One Rust file the barrier reader reads.
struct Src {
    path: String,
    krate: String,
    scope: String,
    views: Arc<Views>,
    fns: Vec<FnItem>,
    /// The parameter names of each of `fns`.
    params: Vec<Vec<String>>,
    imports: Vec<Import>,
}

impl Src {
    fn new(path: &str, raw: &str) -> Src {
        Src::with_views(path, Arc::new(views(raw)))
    }

    fn with_views(path: &str, views: Arc<Views>) -> Src {
        let code = views.code.as_str();
        let fns = fn_table(code);
        let mut params = Vec::with_capacity(fns.len());
        for f in &fns {
            let mut names = Vec::new();
            let open = code[f.sig_start..].find('(').map(|at| f.sig_start + at);
            if let Some(open) = open.filter(|op| *op < f.body_open) {
                if let Some(close) = match_close(code, open, b'(', b')') {
                    for arg in call_args(code, &views.lit, open, close) {
                        let name = py::strip(arg.split(':').next().unwrap_or(""));
                        if !["self", "&self", "&mut self", "mut self"].contains(&name) {
                            names.push(PARAM_MUT.sub_str(name, ""));
                        }
                    }
                }
            }
            params.push(names);
        }
        Src {
            path: path.to_string(),
            krate: crate_of(path),
            scope: scope_of(path),
            views,
            fns,
            params,
            imports: Vec::new(),
        }
    }

    /// The file of `corpus` at `path`, with what it imports.
    fn of_corpus(corpus: &Corpus, path: &str, views: Arc<Views>) -> Src {
        Src {
            imports: imports_of(corpus, path),
            ..Src::with_views(path, views)
        }
    }

    /// Where what this file calls `name` may be declared: in the file itself, then in one it
    /// imports it from, then in the package.
    fn places(&self, name: &str) -> Vec<FnKey> {
        let mut out = vec![(self.scope.clone(), name.to_string())];
        out.extend(self.imports.iter().filter_map(|i| i.declared(name)));
        if let Some((package, _)) = self.scope.split_once('|') {
            out.push((package.to_string(), name.to_string()));
        }
        out
    }

    /// Each of `fns` this file can call, by the name it calls it, the package's first, then those
    /// it imports, then its own, so that the last of a name is the one a call here means.
    fn callable<'e>(&self, fns: impl Iterator<Item = &'e (FnKey, Entry)>) -> Vec<(String, Entry)> {
        let mut out: Vec<(u8, String, Entry)> = Vec::new();
        for ((scope, name), entry) in fns {
            if *scope == self.scope {
                out.push((2, name.clone(), *entry));
            } else if self.scope.split_once('|').is_some_and(|(p, _)| p == scope) {
                out.push((0, name.clone(), *entry));
            }
            let imported = self.imports.iter().filter_map(|i| i.called(scope, name));
            out.extend(imported.map(|bound| (1, bound, *entry)));
        }
        out.sort_by_key(|(rank, ..)| *rank);
        out.into_iter()
            .map(|(_, name, entry)| (name, entry))
            .collect()
    }

    fn lit(&self) -> &str {
        &self.views.lit
    }

    fn code(&self) -> &str {
        &self.views.code
    }

    fn line(&self, idx: usize) -> usize {
        cut(self.code(), 0, idx).matches('\n').count() + 1
    }

    /// (offset, arguments) of each call of `name(` that is not its definition.
    fn calls(&self, name: &str) -> Vec<(usize, Vec<String>)> {
        let code = self.code();
        let mut out = Vec::new();
        for m in call_of(name).finditer(code) {
            let from = back_chars(self.lit(), m.start(), 12, 0);
            if FN_BEFORE.search(cut(code, from, m.start())).is_some() {
                continue;
            }
            let open = m.end() - 1;
            let Some(close) = match_close(code, open, b'(', b')') else {
                continue;
            };
            out.push((m.start(), call_args(code, self.lit(), open, close)));
        }
        out
    }

    /// (start, end) of the statement beginning at `idx`, ending at its `;`.
    fn statement_span(&self, idx: usize) -> Option<(usize, usize)> {
        let mut depth = 0i64;
        for (i, c) in self.code().bytes().enumerate().skip(idx) {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b';' if depth <= 0 => return Some((idx, i)),
                _ => {}
            }
        }
        None
    }

    /// (start, end) of the value of the table a loop walks by its name, `TABLE` or `&TABLE`: a
    /// `const` or `static` of any type, read at its definition in this file.
    fn table_span(&self, walked: &str) -> Option<(usize, usize)> {
        let bare = BARE_TABLE.fullmatch(py::strip(walked))?;
        let table = built(format!(
            r"\b(?:const|static)\s+{}\s*:{BOUND_TYPE}=\s*",
            pyre::escape(bare.g(1))
        ));
        self.statement_span(table.search(self.code())?.end())
    }

    /// The statement from `idx` to its `;`, on the literal view.
    fn statement_after(&self, idx: usize) -> Option<String> {
        self.statement_span(idx)
            .map(|(a, b)| py::strip(cut(self.lit(), a, b)).to_string())
    }
}

/// Component `idx` of every tuple literal of `arity` in a text. A parenthesis after a name,
/// `!`, `>` or a closing bracket is a call, not a tuple.
fn tuple_components(code: &str, lit: &str, arity: usize, idx: usize) -> Vec<String> {
    let mut out = Vec::new();
    for (i, c) in code.bytes().enumerate() {
        if c != b'(' {
            continue;
        }
        let prev = py::rstrip(&code[..i]).chars().next_back();
        if prev.is_some_and(|p| py::is_alnum(p) || "_!>)]".contains(p)) {
            continue;
        }
        let Some(close) = match_close(code, i, b'(', b')') else {
            continue;
        };
        let spans = arg_spans(code, i, close);
        if spans.len() == arity {
            let (a, b) = spans[idx];
            out.push(py::strip(cut(lit, a, b)).to_string());
        }
    }
    out
}

/// A list keyed by insertion, as a Python `dict` iterates: a key set again keeps its place.
struct Ordered<K, V> {
    items: Vec<(K, V)>,
}

impl<K, V> Default for Ordered<K, V> {
    fn default() -> Self {
        Ordered { items: Vec::new() }
    }
}

impl<K: PartialEq, V> Ordered<K, V> {
    fn insert(&mut self, key: K, value: V) {
        match self.items.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => self.items.push((key, value)),
        }
    }

    fn contains(&self, key: &K) -> bool {
        self.items.iter().any(|(k, _)| k == key)
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn iter(&self) -> impl Iterator<Item = &(K, V)> {
        self.items.iter()
    }
}

/// (scope, fn name).
type FnKey = (String, String);
/// (the needle parameter's index, the number of parameters).
type Entry = (usize, usize);
/// (a file, one of its fns), as indexes.
type FnRef = (usize, usize);
/// (path, body offset, identifier): one question to `flows_to_sink`.
type FlowKey = (String, usize, String);

/// What a needle expression reads as.
#[derive(Debug, PartialEq)]
enum Got {
    /// Text to grade.
    Texts(Vec<String>),
    /// A parameter of the wrapper the call sits in: its callers are graded.
    Forwarded,
    /// A value the test itself sends.
    Echo,
}

/// The readable Rust files, with what the barrier reader needs to know about them.
struct Tree<'s> {
    srcs: &'s [Src],
    fn_by_name: HashMap<FnKey, Vec<FnRef>>,
    consts: HashMap<FnKey, Vec<(usize, String)>>,
    aliases: HashMap<(String, String), String>,
    base: HashMap<String, usize>,
    flow: RefCell<HashMap<FlowKey, bool>>,
    wrappers: Ordered<FnKey, Entry>,
    echo_fns: Ordered<FnKey, Entry>,
}

/// {crate: needle index} read off the definition of the base wait fn.
fn base_needle_index(srcs: &[Src]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for s in srcs {
        for (fi, f) in s.fns.iter().enumerate() {
            if f.name == BASE_WAIT {
                if let Some(at) = s.params[fi].iter().position(|p| p == "needle") {
                    out.insert(s.krate.clone(), at);
                }
            }
        }
    }
    out
}

/// Every string literal of `text` as needle material: a plain literal whole, a format
/// template as the literal pieces between its placeholders.
fn pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in string_literals(text) {
        let value = value_of(&l.content, l.raw);
        if value.contains('{') || value.contains('}') {
            out.extend(rust_segments(&value).into_iter().filter(|x| !x.is_empty()));
        } else if !value.is_empty() {
            out.push(value);
        }
    }
    out
}

/// Which of the four bindings a name was last bound by.
#[derive(Clone, Copy, PartialEq)]
enum Binding {
    Let,
    For,
    TupleLet,
    TupleFor,
}

/// (sites with their needle texts, unreadable sites, forwarded count, echo count).
type NeedleSites = (Vec<(Site, String)>, Vec<Site>, usize, usize);

impl<'s> Tree<'s> {
    fn new(srcs: &'s [Src]) -> Tree<'s> {
        let mut fn_by_name: HashMap<FnKey, Vec<FnRef>> = HashMap::new();
        let mut consts: HashMap<FnKey, Vec<(usize, String)>> = HashMap::new();
        let mut aliases = HashMap::new();
        for (si, s) in srcs.iter().enumerate() {
            for m in USE_AS.finditer(s.code()) {
                aliases.insert((s.path.clone(), m.g(2).to_string()), m.g(1).to_string());
            }
            for (fi, f) in s.fns.iter().enumerate() {
                fn_by_name
                    .entry((s.scope.clone(), f.name.clone()))
                    .or_default()
                    .push((si, fi));
            }
            for m in CONST_RE.finditer(s.code()) {
                if let Some(rhs) = s.statement_after(m.end()).filter(|r| !r.is_empty()) {
                    consts
                        .entry((s.scope.clone(), m.g(1).to_string()))
                        .or_default()
                        .push((si, rhs));
                }
            }
        }
        let mut tree = Tree {
            srcs,
            fn_by_name,
            consts,
            aliases,
            base: base_needle_index(srcs),
            flow: RefCell::new(HashMap::new()),
            wrappers: Ordered::default(),
            echo_fns: Ordered::default(),
        };
        let (wrappers, echo_fns) = tree.derive();
        tree.wrappers = wrappers;
        tree.echo_fns = echo_fns;
        tree
    }

    /// The fns `name` can mean in file `si`: the file's own, those it imports, the package's.
    fn fns_named(&self, si: usize, name: &str) -> Vec<FnRef> {
        let mut out = Vec::new();
        for place in self.srcs[si].places(name) {
            if let Some(found) = self.fn_by_name.get(&place) {
                out.extend(found.iter().copied());
            }
        }
        out
    }

    fn flows_to_sink(&self, si: usize, fi: usize, ident: &str, depth: usize) -> bool {
        let s = &self.srcs[si];
        let f = &s.fns[fi];
        let key = (s.path.clone(), f.body_open, ident.to_string());
        let cached = self.flow.borrow().get(&key).copied();
        if let Some(found) = cached {
            return found;
        }
        // A cycle answers "no" rather than looping.
        self.flow.borrow_mut().insert(key.clone(), false);
        let mut found = false;
        let code = s.code();
        let body = &code[f.body_open..f.body_close];
        let mention = built(format!(r"(?<![\w.]){}\b", pyre::escape(ident)));
        for m in mention.finditer(body) {
            let p = f.body_open + m.start();
            for (name, open) in enclosing_calls(code, s.lit(), f.body_open, p) {
                if name.as_deref().is_some_and(|n| SINKS.contains(&n)) {
                    found = true;
                    break;
                }
                if depth < 3 {
                    let spans = match_close(code, open, b'(', b')')
                        .map_or_else(Vec::new, |close| arg_spans(code, open, close));
                    for (k, &(a, b)) in spans.iter().enumerate() {
                        if !(a..b).contains(&p) {
                            continue;
                        }
                        let Some(name) = name.as_deref() else {
                            continue;
                        };
                        for (cs, cf) in self.fns_named(si, name) {
                            let params = &self.srcs[cs].params[cf];
                            if k < params.len() && self.flows_to_sink(cs, cf, &params[k], depth + 1)
                            {
                                found = true;
                            }
                        }
                    }
                }
                if found {
                    break;
                }
            }
            if found {
                break;
            }
        }
        self.flow.borrow_mut().insert(key, found);
        found
    }

    /// (wrappers, echo fns), to a fixed point.
    fn derive(&self) -> (Ordered<FnKey, Entry>, Ordered<FnKey, Entry>) {
        let mut wrappers: Ordered<FnKey, Entry> = Ordered::default();
        let mut echo: Ordered<FnKey, Entry> = Ordered::default();
        let mut changed = true;
        while changed {
            changed = false;
            for (si, s) in self.srcs.iter().enumerate() {
                let mut known: Ordered<String, usize> = Ordered::default();
                for (name, (i, _)) in s.callable(wrappers.iter().chain(echo.iter())) {
                    known.insert(name, i);
                }
                if let Some(i) = self.base.get(&s.krate) {
                    known.insert(BASE_WAIT.to_string(), *i);
                }
                for (fi, f) in s.fns.iter().enumerate() {
                    let k = (s.scope.clone(), f.name.clone());
                    if wrappers.contains(&k) || echo.contains(&k) || f.name == BASE_WAIT {
                        continue;
                    }
                    let params = &s.params[fi];
                    for (name, idx) in known.iter() {
                        let Some(hit) = forwarded_param(s, f, params, name, *idx) else {
                            continue;
                        };
                        let at = params.iter().position(|p| *p == hit).unwrap_or(0);
                        let entry = (at, params.len());
                        if self.flows_to_sink(si, fi, &hit, 0) {
                            echo.insert(k.clone(), entry);
                        } else {
                            wrappers.insert(k.clone(), entry);
                        }
                        changed = true;
                        break;
                    }
                }
            }
        }
        (wrappers, echo)
    }

    fn lookup_const(&self, si: usize, name: &str) -> Vec<(usize, String)> {
        let places = self.srcs[si].places(name);
        let visible = places
            .iter()
            .find_map(|place| self.consts.get(place))
            .cloned()
            .unwrap_or_default();
        let local: Vec<(usize, String)> = visible
            .iter()
            .filter(|(cs, _)| *cs == si)
            .cloned()
            .collect();
        if local.is_empty() {
            visible
        } else {
            local
        }
    }

    /// What a needle expression reads as; none when it is unreadable.
    fn resolve(
        &self,
        si: usize,
        expr: &str,
        enclosing: Option<usize>,
        at: usize,
        depth: usize,
    ) -> Option<Got> {
        let mut e = LEADING_REF.sub_str(py::strip(expr), "");
        for _ in 0..3 {
            e = py::strip(&CONVERSION.sub_str(&e, "")).to_string();
        }
        if depth > 4 {
            return None;
        }
        if IDENT_ONLY.fullmatch(&e).is_some() {
            return self.resolve_ident(si, &e, enclosing, at, depth);
        }
        if e.starts_with('[') && e.ends_with(']') {
            let (mut out, mut any_ok) = (Vec::new(), false);
            for (a, b) in arg_spans(&e, 0, e.len() - 1) {
                let part = &e[a..b];
                if py::strip(part).is_empty() {
                    continue;
                }
                if let Got::Texts(texts) = self.resolve(si, part, enclosing, at, depth + 1)? {
                    out.extend(texts);
                    any_ok = true;
                }
            }
            return Some(if any_ok { Got::Texts(out) } else { Got::Echo });
        }
        if let Some(m) = FIELD_READ.fullmatch(&e) {
            // A field is read for every value a struct literal of the tree gives it, as a run
            // the test stands on is one of the consts that name its lines.
            let given = built(format!(
                r#"\b{}\s*:\s*("(?:[^"\\]|\\.)*")"#,
                pyre::escape(m.g(1))
            ));
            let values: Vec<String> = self
                .srcs
                .iter()
                .flat_map(|s| {
                    given
                        .finditer(s.lit())
                        .iter()
                        .flat_map(|g| pieces(g.g(1)))
                        .collect::<Vec<_>>()
                })
                .collect();
            if !values.is_empty() {
                return Some(Got::Texts(values));
            }
        }
        let mut found = pieces(&e);
        let bare = STRING_LIT.sub_str(&e, "\"\"");
        for m in CALLED.finditer(&bare) {
            for (cs, cf) in self.fns_named(si, m.g(1)) {
                let c = &self.srcs[cs];
                let f = &c.fns[cf];
                found.extend(pieces(cut(c.lit(), f.body_open, f.body_close)));
            }
        }
        if !found.is_empty() {
            return Some(Got::Texts(found));
        }
        // A literal that is empty is a value the reader understood, not one it could not read.
        if string_literals(&e).is_empty() {
            None
        } else {
            Some(Got::Texts(Vec::new()))
        }
    }

    fn resolve_ident(
        &self,
        si: usize,
        e: &str,
        enclosing: Option<usize>,
        at: usize,
        depth: usize,
    ) -> Option<Got> {
        let s = &self.srcs[si];
        if let Some(fi) = enclosing {
            if s.params[fi].iter().any(|p| p == e) {
                let key = (s.scope.clone(), s.fns[fi].name.clone());
                if self.wrappers.contains(&key) {
                    return Some(Got::Forwarded);
                }
                if self.echo_fns.contains(&key) || self.flows_to_sink(si, fi, e, 0) {
                    return Some(Got::Echo);
                }
                return None;
            }
        }
        let lo = enclosing.map_or(0, |fi| s.fns[fi].body_open);
        let name = pyre::escape(e);
        let code = s.code();
        let patterns = [
            (
                Binding::Let,
                format!(r"\blet\s+(?:mut\s+)?{name}\s*(?::[^=;]+)?=\s*"),
            ),
            (Binding::For, format!(r"\bfor\s+(?:mut\s+)?{name}\s+in\s+")),
            (
                Binding::TupleLet,
                format!(r"\blet\s*\(([^()]*\b{name}\b[^()]*)\)\s*(?::[^=;]+)?=\s*"),
            ),
            (
                Binding::TupleFor,
                format!(r"\bfor\s*\(([^()]*\b{name}\b[^()]*)\)\s+in\s+"),
            ),
        ];
        // (binding, start, end, tuple pattern)
        let mut latest: Option<(Binding, usize, usize, String)> = None;
        for (binding, pattern) in patterns {
            let found = finditer_in(&built(pattern), code, lo, at);
            if let Some(m) = found.last() {
                if latest.as_ref().is_none_or(|l| m.start() > l.1) {
                    let group = m.get(1).unwrap_or("").to_string();
                    latest = Some((binding, m.start(), m.end(), group));
                }
            }
        }
        if let Some((binding, start, end, group)) = latest {
            let span = if matches!(binding, Binding::For | Binding::TupleFor) {
                code[end..].find('{').map(|brace| (end, end + brace))
            } else {
                s.statement_span(end)
            };
            let (a, b) = span?;
            let code_t = &code[a..b];
            let lit_t = py::strip(cut(s.lit(), a, b));
            if matches!(binding, Binding::TupleLet | Binding::TupleFor) {
                let names: Vec<String> = group
                    .split(',')
                    .filter(|n| !py::strip(n).is_empty())
                    .map(|n| MUT_PREFIX.sub_str(py::strip(n), ""))
                    .collect();
                let position = names.iter().position(|n| n == e)?;
                let (mut code_c, mut lit_c) = (code_t, cut(s.lit(), a, b));
                if BARE_TABLE.fullmatch(py::strip(code_t)).is_some() {
                    let (ta, tb) = s.table_span(code_t)?;
                    code_c = &code[ta..tb];
                    lit_c = cut(s.lit(), ta, tb);
                }
                let comps = tuple_components(code_c, lit_c, names.len(), position);
                if comps.is_empty() {
                    return None;
                }
                let mut out = Vec::new();
                for comp in comps {
                    if let Got::Texts(texts) =
                        self.resolve(si, &comp, enclosing, start, depth + 1)?
                    {
                        out.extend(texts);
                    }
                }
                return Some(if out.is_empty() {
                    Got::Echo
                } else {
                    Got::Texts(out)
                });
            }
            if lit_t.is_empty() {
                return None;
            }
            let mut got = self.resolve(si, lit_t, enclosing, start, depth + 1);
            if got.is_none() && binding == Binding::For {
                if let Some((ta, tb)) = s.table_span(code_t) {
                    let table = py::strip(cut(s.lit(), ta, tb));
                    got = self.resolve(si, table, None, 0, depth + 1);
                }
            }
            let got = got?;
            if let (Got::Texts(_), Some(fi)) = (&got, enclosing) {
                if self.flows_to_sink(si, fi, e, 0) {
                    return Some(Got::Echo);
                }
            }
            return Some(got);
        }
        let target = self
            .aliases
            .get(&(s.path.clone(), e.to_string()))
            .map_or(e, String::as_str);
        let mut found = self.lookup_const(si, target);
        if found.is_empty() && target != e {
            // An import of another test file is held by the name it binds.
            found = self.lookup_const(si, e);
        }
        let mut out = Vec::new();
        for (cs, rhs) in found {
            if let Some(Got::Texts(texts)) = self.resolve(cs, &rhs, None, 0, depth + 1) {
                out.extend(texts);
            }
        }
        if !out.is_empty() {
            if let Some(fi) = enclosing {
                // A const the test hands to a program.
                if self.flows_to_sink(si, fi, e, 0) {
                    return Some(Got::Echo);
                }
            }
            return Some(Got::Texts(out));
        }
        None
    }

    fn needle_sites(&self) -> NeedleSites {
        let (mut sites, mut unresolved) = (Vec::new(), Vec::new());
        let (mut forwarded, mut echo) = (0, 0);
        for (si, s) in self.srcs.iter().enumerate() {
            let mut names: Ordered<String, (usize, Option<usize>)> = Ordered::default();
            if let Some(i) = self.base.get(&s.krate) {
                names.insert(BASE_WAIT.to_string(), (*i, None));
            }
            for (name, (i, np)) in s.callable(self.wrappers.iter().chain(self.echo_fns.iter())) {
                names.insert(name, (i, Some(np)));
            }
            for (name, (idx, nparams)) in names.iter() {
                for (at, args) in s.calls(name) {
                    if nparams.is_some_and(|np| args.len() != np) || *idx >= args.len() {
                        continue;
                    }
                    let enclosing = innermost(&s.fns, at);
                    let got = self.resolve(si, &args[*idx], enclosing, at, 0);
                    let site = Site {
                        path: s.path.clone(),
                        line: s.line(at),
                        fn_name: name.clone(),
                        expr: args[*idx].clone(),
                    };
                    match got {
                        None => unresolved.push(site),
                        Some(Got::Forwarded) => forwarded += 1,
                        Some(Got::Echo) => echo += 1,
                        Some(Got::Texts(texts)) => {
                            let send_and_wait = s
                                .places(name)
                                .iter()
                                .any(|place| self.echo_fns.contains(place));
                            if send_and_wait {
                                // A caller of a send-and-wait fn.
                                echo += 1;
                                continue;
                            }
                            for text in texts {
                                sites.push((site.clone(), text));
                            }
                        }
                    }
                }
            }
        }
        (sites, unresolved, forwarded, echo)
    }
}

/// The parameter of `f` it hands to a call of `name` in the needle's position, if any.
fn forwarded_param(
    s: &Src,
    f: &FnItem,
    params: &[String],
    name: &str,
    idx: usize,
) -> Option<String> {
    let code = s.code();
    for m in call_of(name).finditer(&code[f.body_open..f.body_close]) {
        let open = f.body_open + m.end() - 1;
        let Some(close) = match_close(code, open, b'(', b')') else {
            continue;
        };
        let args = call_args(code, s.lit(), open, close);
        if idx < args.len() {
            let arg = py::strip(args[idx].trim_start_matches(['&', '*']));
            if params.iter().any(|p| p == arg) {
                return Some(arg.to_string());
            }
        }
    }
    None
}

/// The `barrier-origin` / `barrier-producer` comments of one crate.
#[derive(Default)]
struct Declarations {
    origins: Vec<OriginDecl>,
    producers: Vec<ProducerDecl>,
}

/// One `barrier-origin` declaration.
struct OriginDecl {
    kind: String,
    needle: String,
    /// The citation's anchor, when the declaration gives one.
    anchor: Option<String>,
    used: bool,
    path: String,
}

/// One `barrier-producer` declaration.
struct ProducerDecl {
    path: String,
    template: String,
    needle: String,
    used: bool,
    declared_in: String,
}

/// A producer file's literal values; none when it is not a producer file.
type ReadLiterals<'r> = &'r dyn Fn(&str) -> Option<Vec<String>>;

impl Declarations {
    fn new(files: &[(&str, &str)]) -> Declarations {
        let mut d = Declarations::default();
        for &(path, raw) in files {
            for m in ORIGIN.finditer(raw) {
                let anchor = m
                    .get(3)
                    .filter(|c| !c.is_empty())
                    .map(|_| m.g(4).to_string());
                d.origins.push(OriginDecl {
                    kind: m.g(1).to_string(),
                    needle: unescape_rust_string(m.g(2)),
                    anchor,
                    used: false,
                    path: path.to_string(),
                });
            }
            for m in PRODUCER.finditer(raw) {
                d.producers.push(ProducerDecl {
                    path: m.g(1).to_string(),
                    template: unescape_rust_string(m.g(2)),
                    needle: unescape_rust_string(m.g(3)),
                    used: false,
                    declared_in: path.to_string(),
                });
            }
        }
        d
    }

    /// The kind of a declaration that names this needle exactly, whose citation (when given)
    /// shares text with it, and, for a program, that the barrier's own file names.
    fn origin(&mut self, needle: &str, site_raw: &str) -> Option<String> {
        let body = ORIGIN.sub_str(site_raw, "");
        for d in &mut self.origins {
            let kind = d.kind.as_str();
            let Some((_, tokens)) = FOREIGN_KINDS.iter().find(|(k, _)| *k == kind) else {
                continue;
            };
            if d.needle != needle {
                continue;
            }
            if !tokens.is_empty() && !tokens.iter().any(|t| body.contains(*t)) {
                continue;
            }
            if let Some(anchor) = &d.anchor {
                if !(needle.contains(anchor.as_str()) || anchor.contains(needle)) {
                    continue;
                }
            }
            d.used = true;
            return Some(d.kind.clone());
        }
        None
    }

    /// Whether a declaration names this needle, its template covers it, and its file holds
    /// that template.
    fn producer(&mut self, needle: &str, read_literals: ReadLiterals) -> bool {
        for d in &mut self.producers {
            if d.needle != needle {
                continue;
            }
            let held = read_literals(&d.path)
                .is_some_and(|literals| literals.iter().any(|l| l.contains(d.template.as_str())));
            if !held {
                continue;
            }
            let segs = if ends_with_c(&d.path) {
                c_segments(&d.template)
            } else {
                rust_segments(&d.template)
            };
            let floor = MIN_LITERAL.min(chars(needle));
            if coverage(needle, &segs, true) >= floor && floor > 0 {
                d.used = true;
                return true;
            }
        }
        false
    }

    fn stale(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .origins
            .iter()
            .filter(|d| !d.used)
            .map(|d| {
                format!(
                    "{}: `// barrier-origin: {} \"{}\"`",
                    d.path, d.kind, d.needle
                )
            })
            .collect();
        out.extend(self.producers.iter().filter(|d| !d.used).map(|d| {
            format!(
                "{}: `// barrier-producer: {} @ \"{}\" for \"{}\"`",
                d.declared_in, d.path, d.template, d.needle
            )
        }));
        out
    }
}

/// What a run read and graded, for the report.
#[derive(Default)]
struct Population {
    needles: usize,
    tally: BTreeMap<String, usize>,
    unresolved: Vec<Site>,
    forwarded: usize,
    echo: usize,
    weak: usize,
    wrappers: usize,
    echo_fns: usize,
    producers: BTreeMap<String, usize>,
}

fn grade(
    srcs: &[Src],
    producers: &Producers,
    raw_by_path: &[(&str, &str)],
    read_literals: ReadLiterals,
) -> (Vec<String>, Population) {
    let tree = Tree::new(srcs);
    let (sites, unresolved, forwarded, echo) = tree.needle_sites();
    let mut findings = Vec::new();
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    let mut weak = 0;
    let raw_of: HashMap<&str, &str> = raw_by_path.iter().copied().collect();
    let mut by_crate: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for &(path, raw) in raw_by_path {
        if raw.contains("barrier-origin:") || raw.contains("barrier-producer:") {
            by_crate
                .entry(crate_of(path))
                .or_default()
                .push((path, raw));
        }
    }
    let mut decls: BTreeMap<String, Declarations> = by_crate
        .iter()
        .map(|(c, files)| (c.clone(), Declarations::new(files)))
        .collect();
    let mut kinds: Vec<&str> = FOREIGN_KINDS.iter().map(|(k, _)| *k).collect();
    kinds.sort_unstable();
    let kinds = kinds.join(", ");
    for (site, needle) in &sites {
        if py::strip(needle).is_empty() {
            continue;
        }
        if let Some((kind, best)) = producers.cover(needle) {
            *tally.entry(kind.to_string()).or_default() += 1;
            if kind == "template" && best < WEAK_BELOW {
                weak += 1;
            }
            continue;
        }
        if let Some(d) = decls.get_mut(&crate_of(&site.path)) {
            if d.producer(needle, read_literals) {
                *tally.entry("declared:producer".to_string()).or_default() += 1;
                continue;
            }
            let site_raw = raw_of.get(site.path.as_str()).copied().unwrap_or("");
            if let Some(origin) = d.origin(needle, site_raw) {
                *tally.entry(format!("declared:{origin}")).or_default() += 1;
                continue;
            }
        }
        let quoted = needle.replace('"', "\\\"");
        findings.push(format!(
            "{}:{}  `{}(..)` waits for {} and no producer in the tree can print it: no literal \
             or template of any non-test crate source, C source or embedded probe accounts for \
             it. Either the producer's wording moved, or the producer is not in this tree -- \
             then declare it in this file: // barrier-origin: <kind> \"{quoted}\" [-- \
             `<upstream path>` @ `<anchor>`] (kinds: {kinds}), or, for a wz template the matcher \
             cannot reach: // barrier-producer: <path> @ \"<template>\" for \"{quoted}\"",
            site.path,
            site.line,
            site.fn_name,
            py_repr_str(needle),
        ));
    }
    // A declaration is only as good as the barrier it explains: every crate that declares
    // something is read, whether or not it needed the declaration this run.
    for (krate, d) in &decls {
        for text in d.stale() {
            findings.push(format!(
                "{text} declares a barrier text that nothing in crate {krate} waits for any \
                 more: the declaration is stale (a reworded needle, a deleted barrier, a \
                 template that no longer covers it, or a needle the tree's own producers now \
                 account for)"
            ));
        }
    }
    let population = Population {
        needles: sites.len(),
        tally,
        unresolved,
        forwarded,
        echo,
        weak,
        wrappers: tree.wrappers.len(),
        echo_fns: tree.echo_fns.len(),
        producers: producers.count.clone(),
    };
    (findings, population)
}

fn report(findings: &[String], pop: &Population) -> Report {
    let mut report = Report::default();
    let count = |map: &BTreeMap<String, usize>, key: &str| map.get(key).copied().unwrap_or(0);
    let declared: usize = pop
        .tally
        .iter()
        .filter(|(k, _)| k.starts_with("declared:"))
        .map(|(_, v)| v)
        .sum();
    report.out(format!(
        "  barrier-needle: {} needle(s) at {} wait fn(s) ({} derived wrapper(s)): {} plain, {} \
         template, {} declared",
        pop.needles,
        1 + pop.wrappers,
        pop.wrappers,
        count(&pop.tally, "plain"),
        count(&pop.tally, "template"),
        declared
    ));
    let read: Vec<String> = pop
        .producers
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect();
    report.out(format!(
        "  barrier-needle: producers read -- {}",
        read.join(", ")
    ));
    report.out(format!(
        "  barrier-needle: not graded, by rule -- {} forwarding argument(s) (graded at the \
         wrapper's callers), {} value(s) the test itself sends ({} send-and-wait fn(s))",
        pop.forwarded, pop.echo, pop.echo_fns
    ));
    report.out(format!(
        "  barrier-needle: {} argument(s) UNREADABLE; {} template needle(s) rest on fewer than {} \
         literal characters",
        pop.unresolved.len(),
        pop.weak,
        WEAK_BELOW
    ));
    let empty: Vec<&str> = ["rust", "c"]
        .into_iter()
        .filter(|k| count(&pop.producers, k) == 0)
        .collect();
    if pop.needles == 0 || !empty.is_empty() {
        let classes = if empty.is_empty() {
            "none".to_string()
        } else {
            let quoted: Vec<String> = empty.iter().copied().map(py_repr_str).collect();
            format!("[{}]", quoted.join(", "))
        };
        report.err(format!(
            "  FAIL barrier-needle: a population is EMPTY (needles {}, empty producer classes \
             {classes}) -- the reader stopped matching, which a green would hide",
            pop.needles
        ));
        report.code = 2;
        return report;
    }
    for u in &pop.unresolved {
        let expr: String = u.expr.chars().take(60).collect();
        report.err(format!(
            "  FAIL {}:{}  `{}(..)` needle expression {} is neither a literal, a format! \
             template nor an identifier bound to one in this file, so this gate cannot say what \
             it waits for",
            u.path,
            u.line,
            u.fn_name,
            py_repr_str(&expr)
        ));
    }
    for f in findings {
        report.err(format!("  FAIL {f}"));
    }
    if !findings.is_empty() || !pop.unresolved.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(
        "  barrier-needle: OK -- every e2e barrier waits on text some producer in the tree can \
         print, or declares who does",
    );
    report
}

/// The literals of a file a declaration may name as its needle's producer (not test support, not
/// test code), and for a Rust file the template of each of its part arrays; none when it is no such
/// file.
fn producer_literals(corpus: &Corpus, rel: &str) -> Option<Vec<String>> {
    let text = corpus.text(rel).ok().flatten()?;
    if ends_with_c(rel) {
        let stripped = strip_comments(text, false);
        return Some(
            string_literals(&stripped)
                .iter()
                .map(|l| value_of(&l.content, false))
                .collect(),
        );
    }
    if !rel.contains("/src/") || is_test_support(&crate_of(rel)) {
        return None;
    }
    let v = views(text);
    let spans = test_spans(&v.code);
    let mut literals: Vec<String> = string_literals(&v.lit)
        .iter()
        .filter(|l| !inside(&spans, l.start))
        .map(|l| value_of(&l.content, l.raw))
        .collect();
    literals.extend(
        part_array_templates(&v.lit)
            .into_iter()
            .filter(|(s, _)| !inside(&spans, *s))
            .map(|(_, template)| template),
    );
    Some(literals)
}

/// One tracked Rust file under `crates/`.
struct RustFile<'c> {
    path: &'c str,
    raw: &'c str,
    views: Arc<Views>,
}

fn is_producer_source(rel: &str) -> bool {
    rel.contains("/src/") && !not_a_producer(&crate_of(rel))
}

fn load_producers(
    corpus: &Corpus,
    rust: &[RustFile],
    c_paths: &[&SourceFile],
    scripts: &[&SourceFile],
) -> Result<Producers, String> {
    let mut prod = Producers::default();
    // A script that patches the vendored examples to print a line carries that C as a heredoc,
    // so a printf format inside a shell script is a producer of the foreign CLI.
    for f in scripts {
        let Ok(text) = f.text() else {
            continue;
        };
        for m in PRINTF_IN_SCRIPT.finditer(text) {
            prod.add(f.path(), "script", c_segments(&value_of(m.g(1), false)));
        }
    }
    let mut skipped_test_files = HashSet::new();
    for r in rust {
        if is_producer_source(r.path) {
            skipped_test_files.extend(test_module_files(r.path, &r.views.code));
        }
    }
    for r in rust {
        if !is_producer_source(r.path)
            || skipped_test_files.contains(r.path)
            || py::basename(r.path) == "tests.rs"
        {
            continue;
        }
        let spans = test_spans(&r.views.code);
        for l in string_literals(&r.views.lit) {
            if !inside(&spans, l.start) {
                prod.add(r.path, "rust", rust_segments(&value_of(&l.content, l.raw)));
            }
        }
        for (s, template) in part_array_templates(&r.views.lit) {
            if !inside(&spans, s) {
                prod.add(r.path, "rust", rust_segments(&template));
            }
        }
    }
    for r in rust {
        if !r.raw.contains("printf(") && !r.raw.contains("#include") {
            continue;
        }
        for l in string_literals(&r.views.lit) {
            if l.content.contains("printf(") || l.content.contains("#include") {
                let body = value_of(&l.content, l.raw);
                for inner in string_literals(&body) {
                    prod.add(
                        r.path,
                        "probe",
                        c_segments(&value_of(&inner.content, inner.raw)),
                    );
                }
            }
        }
    }
    let mut c_texts: Vec<(String, String)> = Vec::new();
    let stripped = corpus.par_map(c_paths, |f| f.text().map(|t| strip_comments(t, false)));
    for (f, text) in c_paths.iter().zip(stripped) {
        // An unreadable file is skipped, as the script skips an `OSError`.
        if let Ok(text) = text {
            c_texts.push((f.path().to_string(), text));
        }
    }
    if let Some(pico) = corpus
        .submodule(PICO_ROOT)
        .map_err(|e| format!("{PICO_ROOT}: {e}"))?
    {
        let files: Vec<&SourceFile> = pico
            .files_in(&["**/*.c", "**/*.h"])
            .filter(|f| f.path().ends_with(".c") || f.path().ends_with(".h"))
            .collect();
        let stripped = pico.par_map(&files, |f| f.text().map(|t| strip_comments(t, false)));
        for (f, text) in files.iter().zip(stripped) {
            if let Ok(text) = text {
                c_texts.push((format!("{PICO_ROOT}/{}", f.path()), text));
            }
        }
    }
    for (path, text) in &c_texts {
        for l in string_literals(text) {
            prod.add(path, "c", c_segments(&value_of(&l.content, false)));
        }
    }
    Ok(prod)
}

/// The vendored foreign CLI the e2e lanes drive.
const PICO_ROOT: &str = "vendor/zenoh-pico";

/// What the gate reads: the barrier files, the producers and every Rust file's text.
struct Loaded<'c> {
    srcs: Vec<Src>,
    producers: Producers,
    raw_by_path: Vec<(&'c str, &'c str)>,
}

fn load_tree(corpus: &Corpus) -> Result<Loaded<'_>, String> {
    let outside_target = |p: &str| !p.contains("/target/");
    let rust_files: Vec<&SourceFile> = corpus
        .files_in(&["crates/**/*.rs"])
        .filter(|f| {
            let p = f.path();
            p.starts_with("crates/") && p.ends_with(".rs") && outside_target(p)
        })
        .collect();
    let read = corpus.par_map(&rust_files, |f| {
        f.text().map(|raw| (raw, Arc::new(views(raw))))
    });
    let mut rust = Vec::with_capacity(read.len());
    for (f, got) in rust_files.iter().zip(read) {
        let (raw, views) = got.map_err(|e| format!("{}: {e}", f.path()))?;
        rust.push(RustFile {
            path: f.path(),
            raw,
            views,
        });
    }
    // A caller of a wrapper need not mention the base wait, and a wrapper may forward to another
    // wrapper, so the readable set grows to a fixed point.
    let mut taken = vec![false; rust.len()];
    let mut srcs = Vec::new();
    for (k, r) in rust.iter().enumerate() {
        if r.raw.contains(BASE_WAIT) {
            taken[k] = true;
            srcs.push(Src::of_corpus(corpus, r.path, Arc::clone(&r.views)));
        }
    }
    loop {
        let names: BTreeSet<String> = Tree::new(&srcs)
            .wrappers
            .iter()
            .map(|((_, n), _)| n.clone())
            .collect();
        let calls: Vec<(&str, Arc<Re>)> = names
            .iter()
            .map(|n| (n.as_str(), call_of(n.as_str())))
            .collect();
        let more: Vec<usize> = (0..rust.len())
            .filter(|k| {
                !taken[*k]
                    && calls.iter().any(|(n, call)| {
                        let raw = rust[*k].raw;
                        // A file may import the wrapper by another name and call that.
                        raw.contains(n) && (call.is_match(raw) || raw.contains(&format!("{n} as ")))
                    })
            })
            .collect();
        if more.is_empty() {
            break;
        }
        for k in more {
            taken[k] = true;
            srcs.push(Src::of_corpus(
                corpus,
                rust[k].path,
                Arc::clone(&rust[k].views),
            ));
        }
    }
    let c_paths: Vec<&SourceFile> = corpus
        .files_in(&C_EXT.map(|ext| format!("**/*{ext}")))
        .filter(|f| {
            let p = f.path();
            ends_with_c(p) && !p.starts_with("vendor/") && outside_target(p)
        })
        .collect();
    let scripts: Vec<&SourceFile> = corpus
        .files_in(&["scripts/**/*.sh"])
        .filter(|f| {
            let p = f.path();
            p.starts_with("scripts/") && p.ends_with(".sh") && outside_target(p)
        })
        .collect();
    let producers = load_producers(corpus, &rust, &c_paths, &scripts)?;
    let raw_by_path = rust.iter().map(|r| (r.path, r.raw)).collect();
    Ok(Loaded {
        srcs,
        producers,
        raw_by_path,
    })
}

fn run(corpus: &Corpus) -> Report {
    let loaded = match load_tree(corpus) {
        Ok(loaded) => loaded,
        Err(e) => {
            return Report::refused(format!("  FAIL barrier-needle: cannot read the tree ({e})"))
        }
    };
    let read = |rel: &str| producer_literals(corpus, rel);
    let (findings, pop) = grade(&loaded.srcs, &loaded.producers, &loaded.raw_by_path, &read);
    BUILT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
    report(&findings, &pop)
}

fn fixture_producers(literals: &[&str], kind: &str) -> Producers {
    let mut p = Producers::default();
    for text in literals {
        let segs = if kind == "rust" {
            rust_segments(text)
        } else {
            c_segments(text)
        };
        p.add("fx", kind, segs);
    }
    p
}

/// The selftest's rows, printed as the script prints them.
#[derive(Default)]
struct Rows {
    report: Report,
    failed: Vec<String>,
}

impl Rows {
    fn expect(&mut self, label: &str, cond: bool) {
        let mark = if cond { "ok" } else { "FAIL" };
        self.report.out(format!("  selftest {label:<66} {mark}"));
        if !cond {
            self.failed.push(label.to_string());
        }
    }
}

fn sorted(texts: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = texts.into_iter().collect();
    out.sort();
    out
}

fn texts_of(sites: &[(Site, String)]) -> Vec<String> {
    sorted(sites.iter().map(|(_, t)| t.clone()))
}

/// The literal reader and the matcher.
fn literal_rows(rows: &mut Rows) {
    let parts_src = concat!(
        "port.log(&[\n    Str(P::NAME),\n    Str(\": session established, peer \"),\n",
        "    Hex32(zid),\n]);\nport.log(&[Str(P::NAME), Str(\": session lost\")]);\n",
        "let table = [0u8; 4];\nport.log(&[Str(\"HOST-WZ-LISTEN \"), Str(LISTEN)]);\n",
        "port.log(&[Str(\"a{b}\"), LogPart::Str(r\"c\")]);\n"
    );
    let got: Vec<String> = part_array_templates(parts_src)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    rows.expect(
        "a part array reads as its template, every non-literal part a value",
        got == [
            "{}: session established, peer {}",
            "{}: session lost",
            "HOST-WZ-LISTEN {}",
            "a{{b}}c",
        ],
    );
    let mut from_parts = Producers::default();
    for template in &got {
        from_parts.add("fx", "rust", rust_segments(template));
    }
    rows.expect(
        "a needle a part array prints is covered by it",
        from_parts.cover("slot-reporter: session lost").is_some()
            && from_parts
                .cover("HOST-WZ-LISTEN tcp/127.0.0.1:17475")
                .is_some(),
    );
    rows.expect(
        "a needle no part array prints is not",
        from_parts.cover("slot-reporter: session closed").is_none(),
    );
    let reworded = "plugin '{declared}' stays Declared -- load failed: {why}";
    let fixed = "plugin load failed: {why}";
    rows.expect(
        "R2676 needle vs the reworded line is NOT covered",
        fixture_producers(&[reworded], "rust")
            .cover("plugin load failed")
            .is_none(),
    );
    rows.expect(
        "R2676 needle vs the repaired line is covered",
        fixture_producers(&[fixed], "rust")
            .cover("plugin load failed")
            .is_some(),
    );
    rows.expect(
        "a needle crossing a placeholder is covered by its template",
        fixture_producers(&["peer: face {} UP"], "rust")
            .cover("peer: face 0 UP")
            .is_some(),
    );
    rows.expect(
        "a needle ending inside a value is covered (steps=1)",
        fixture_producers(&["SCRIPT COMPLETE steps={}"], "rust")
            .cover("SCRIPT COMPLETE steps=1")
            .is_some(),
    );
    rows.expect(
        "a template with almost no literal text proves nothing",
        fixture_producers(&["{}: {}"], "rust")
            .cover("plugin load failed: boom")
            .is_none(),
    );
    rows.expect(
        "a value with whitespace is not one token",
        fixture_producers(&["wz plugin: {} failed"], "rust")
            .cover("plugin load failed")
            .is_none(),
    );
    let outside = [
        "a prefix of text ".to_string(),
        " suffix of text".to_string(),
    ];
    rows.expect(
        "a needle wholly inside placeholders scores zero",
        coverage("abcdef", &outside, false) == 0,
    );
    rows.expect(
        "a C template reads %s and %d as placeholders",
        fixture_producers(&["seq=%d size=%s"], "c")
            .cover("seq=3 size=big")
            .is_some(),
    );
    let listening = "wz accept: listening on {} ({})";
    rows.expect(
        "a needle with no literal run is left to a declaration",
        fixture_producers(&[listening], "rust")
            .cover("(unixpipe)")
            .is_none()
            && coverage("(unixpipe)", &rust_segments(listening), false) == 2,
    );
    let cases: Vec<(&str, Vec<String>)> = vec![
        (
            "plugin load failed",
            rust_segments("plugin '{declared}' stays Declared -- load failed: {x}"),
        ),
        (
            "plugin load failed",
            rust_segments("plugin load failed: {x}"),
        ),
        ("peer: face 0 UP", rust_segments("peer: face {} UP")),
        ("(unixpipe)", rust_segments(listening)),
        (
            "SCRIPT COMPLETE steps=1",
            rust_segments("SCRIPT COMPLETE steps={}"),
        ),
        ("abcdef", outside.to_vec()),
        ("x:y", rust_segments("{}: {}")),
        (
            "face 0 UP (peer <anonymous peer>",
            rust_segments("face {} UP (peer {})"),
        ),
    ];
    let agree = cases.iter().all(|(n, s)| {
        [false, true]
            .into_iter()
            .all(|sp| coverage(n, s, sp) == coverage_exact(n, s, sp).min(STRONG))
    });
    rows.expect(
        "the bit-parallel matcher agrees with the exact one on every fixture",
        agree,
    );
    let spaced = rust_segments("face {} UP (peer {})");
    rows.expect(
        "a value with whitespace is covered only where a human declared it",
        coverage("face 0 UP (peer <anonymous peer>", &spaced, false) == 0
            && coverage("face 0 UP (peer <anonymous peer>", &spaced, true) >= 2,
    );
    rows.expect(
        "a crate of the zenoh family is not a producer, and its neighbours are",
        ["wz-zenoh", "wz-zenoh-keyexpr", "wz-zenoh-result"]
            .into_iter()
            .all(not_a_producer)
            && !["wz", "wz-capi-c", "wz-zenohd-like", "wz-session-core"]
                .into_iter()
                .any(not_a_producer)
            && not_a_producer("wz-integration-tests"),
    );
    let code = strip_comments(
        concat!(
            "fn real() { log(\"kept\"); }\n#[cfg(test)]\nmod tests { fn t() { ",
            "assert!(m.contains(\"only in a test\")); } }\n"
        ),
        true,
    );
    let spans = test_spans(&code);
    rows.expect(
        "a #[cfg(test)] mod is a span that excludes its literals",
        spans.len() == 1 && !code[..spans[0].0].contains("only in a test"),
    );
    let gated = strip_comments(
        concat!(
            "#[cfg(all(test, feature = \"dissect\", feature = \"network-codecs\"))]\n",
            "mod window_tests;\n#[cfg(any(test, feature = \"x\"))]\nmod shared;\n",
            "#[cfg(not(test))]\nmod other;\n"
        ),
        true,
    );
    let named: BTreeSet<String> = test_module_files("crates/fx/src/lib.rs", &gated)
        .iter()
        .map(|p| py::basename(p).to_string())
        .collect();
    rows.expect(
        "a cfg(all(test, ..)) module file is a test file, any/not(test) are not",
        named.contains("window_tests.rs")
            && !named.contains("shared.rs")
            && !named.contains("other.rs"),
    );
}

const WAIT_TEXT: &str = concat!(
    "fn wait_for_substring(file: &mut File, needle: &str, t: u64) -> Result<(), ()> { Ok(()) }\n",
    "fn wait_for_marker(f: &mut File, needle: &str, b: u64) {\n",
    "    let _ = wait_for_substring(f, needle, b);\n}\n",
    "fn a_test() {\n    wait_for_marker(&mut f, \"never printed\", 5);\n",
    "    child.wait();\n    let tail = format!(\"seq={n} ok\");\n",
    "    wait_for_substring(&mut f, &tail, 5);\n}\n"
);

const WAIT_DEF: &str = "fn wait_for_substring(file: &mut File, needle: &str, t: u64) {}\n";

/// The barrier reader: wrappers, needles, scopes and echoes.
fn reader_rows(rows: &mut Rows) {
    let src = Src::new("crates/c/tests/t.rs", WAIT_TEXT);
    let one = std::slice::from_ref(&src);
    let tree = Tree::new(one);
    rows.expect(
        "a fn forwarding its needle parameter is derived as a wrapper",
        tree.wrappers.items == [((scope_of(&src.path), "wait_for_marker".to_string()), (1, 3))],
    );
    let (sites, unresolved, forwarded, _echo) = tree.needle_sites();
    rows.expect(
        "callers' literals and let-bound templates are needles",
        texts_of(&sites) == [" ok", "never printed", "seq="],
    );
    rows.expect(
        "the forwarding call is skipped and nothing is unreadable",
        forwarded == 1 && unresolved.is_empty(),
    );
    let fielded = Src::new(
        "crates/c/tests/f.rs",
        &format!(
            "{WAIT_DEF}{}",
            concat!(
                "const RUN: Run = Run { dialled: \"opened at\" };\n",
                "fn a_test() {\n    wait_for_substring(&mut f, engine.run.dialled, 5);\n}\n",
            )
        ),
    );
    let (fsites, funres, _ff, _fe) = Tree::new(std::slice::from_ref(&fielded)).needle_sites();
    rows.expect(
        "a needle read off a field is every value a struct literal gives that field",
        texts_of(&fsites) == ["opened at"] && funres.is_empty(),
    );
    let src2 = Src::new(
        "crates/c/tests/u.rs",
        &WAIT_TEXT.replace("\"never printed\"", "mystery(1)"),
    );
    let (_s, unres2, _f, _e) = Tree::new(std::slice::from_ref(&src2)).needle_sites();
    rows.expect(
        "an argument the reader cannot parse is reported, not dropped",
        unres2.len() == 1,
    );

    // A loop over a table by its name reads the table where it is defined, whether the loop takes
    // an element whole or by its parts, and an array type's length is part of the type.
    let looped = Src::new(
        "crates/c/tests/l.rs",
        &format!(
            "{WAIT_DEF}{}",
            concat!(
                "const LINES: [&str; 2] = [\"line one\", \"line two\"];\n",
                "const PAIRS: [(&str, u8); 1] = [(\"a pair\", 1)];\n",
                "const SENT: &[&str] = &[\"sent one\"];\n",
                "fn t1() { for line in LINES { wait_for_substring(&mut f, line, 5); } }\n",
                "fn t2() { for (line, _n) in PAIRS { wait_for_substring(&mut f, line, 5); } }\n",
                "fn t3() {\n    for value in SENT {\n",
                "        Command::new(z).args([\"-v\", value]).spawn();\n",
                "        wait_for_substring(&mut f, value, 5);\n    }\n}\n",
                "fn t4() { for line in made_elsewhere { wait_for_substring(&mut f, line, 5); } }\n",
            )
        ),
    );
    let (lsites, lunres, _lf, lechoed) = Tree::new(std::slice::from_ref(&looped)).needle_sites();
    rows.expect(
        "a needle a loop takes from a named table is every element of the table",
        texts_of(&lsites) == ["a pair", "line one", "line two"],
    );
    rows.expect(
        "an element the loop's body sends is skipped as test-sent",
        lechoed == 1,
    );
    rows.expect(
        "a loop over a name that is no table of the file is reported, not dropped",
        lunres.len() == 1 && lunres[0].expr == "line",
    );

    // Two integration-test files of one package are two crates.
    let forwarding = Src::new(
        "crates/c/tests/forwarding.rs",
        &format!(
            "{WAIT_DEF}{}",
            concat!(
                "fn run(f: &mut File, needle: &str) { wait_for_substring(f, needle, 5); }\n",
                "fn t() { run(&mut f, \"one text\"); }\n"
            )
        ),
    );
    let local = Src::new(
        "crates/c/tests/local.rs",
        &format!(
            "{WAIT_DEF}{}",
            concat!(
                "fn run(label: &str, args: &[String]) -> String { label.to_string() }\n",
                "fn t() { let args = vec![]; run(\"REF\", &args); }\n"
            )
        ),
    );
    let forwarding_key = (scope_of(&forwarding.path), "run".to_string());
    let local_key = (scope_of(&local.path), "run".to_string());
    let pair = [forwarding, local];
    let both = Tree::new(&pair);
    let (bsites, bunres, _bf, _be) = both.needle_sites();
    rows.expect(
        "a wrapper of one test file is not a wrapper in another test file of its package",
        bunres.is_empty()
            && texts_of(&bsites) == ["one text"]
            && both.wrappers.contains(&forwarding_key)
            && !both.wrappers.contains(&local_key),
    );
    // A module a test file shares from a subdirectory belongs to the package.
    let shared = Src::new(
        "crates/c/tests/support/mod.rs",
        &format!(
            "{WAIT_DEF}{}",
            "pub fn wait_for_line(f: &mut File, needle: &str) { wait_for_substring(f, needle, 5); }\n"
        ),
    );
    let user = Src::new(
        "crates/c/tests/user.rs",
        "fn t() { wait_for_line(&mut f, \"a shared wait\"); }\n",
    );
    let shared_pair = [shared, user];
    let (ssites, sunres, _sf, _se) = Tree::new(&shared_pair).needle_sites();
    rows.expect(
        "a wrapper in a shared test module is seen from a test file",
        sunres.is_empty()
            && ssites.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>() == ["a shared wait"],
    );

    // A value the test sends is not producer text, and a barrier on a `let` binding is graded
    // against the binding in its own function, not a namesake.
    let echo = Src::new(
        "crates/c/tests/e.rs",
        concat!(
            "fn wait_for_substring(file: &mut File, needle: &str, t: u64) {}\n",
            "fn send_and_wait(z: &str, payload: &str) {\n",
            "    Command::new(z).args([\"-v\", payload]).spawn();\n",
            "    wait_for_substring(&mut f, payload, 5);\n}\n",
            "fn t1() { send_and_wait(\"z\", \"PAYLOAD-A\"); }\n",
            "fn t2() {\n    let marker = \"wz says this\";\n",
            "    wait_for_substring(&mut f, marker, 5);\n}\n",
            "fn t3() {\n    let marker = \"a different line\";\n",
            "    wait_for_substring(&mut f, marker, 5);\n}\n"
        ),
    );
    let echo_key = (scope_of(&echo.path), "send_and_wait".to_string());
    let echo_one = [echo];
    let tree = Tree::new(&echo_one);
    let (esites, eunres, _ef, eskipped) = tree.needle_sites();
    rows.expect(
        "a send-and-wait fn is an echo fn, not a wrapper",
        tree.echo_fns.contains(&echo_key) && tree.wrappers.is_empty(),
    );
    rows.expect(
        "its callers' values are skipped as test-sent",
        eskipped >= 2 && eunres.is_empty(),
    );
    rows.expect(
        "a let binding resolves to its own function's value only",
        texts_of(&esites) == ["a different line", "wz says this"],
    );
    let none = |_: &str| -> Option<Vec<String>> { None };
    let (findings, _pop) = grade(
        one,
        &fixture_producers(&["something else entirely"], "rust"),
        &[(src.path.as_str(), "")],
        &none,
    );
    rows.expect("an uncovered needle is a finding", findings.len() == 3);
}

/// The two declarations, and the empty population.
fn declaration_rows(rows: &mut Rows) {
    let body = "fn x() { spawn(zenohd_binary()); wait_for_substring(f, \"ZID:\", t); }\n";
    let head = "// barrier-origin: zenohd \"ZID:\"";
    let cited = format!("{head}{}", concat!(" -- `a/b", ".rs` @ `Using ZID:`\n"));
    let mut d = Declarations::new(&[("a.rs", cited.as_str())]);
    rows.expect(
        "a matching origin declaration is accepted and counted as used",
        d.origin("ZID:", body).as_deref() == Some("zenohd") && d.stale().is_empty(),
    );
    let bare = format!("{head}\n");
    let mut d = Declarations::new(&[("a.rs", bare.as_str())]);
    rows.expect(
        "a declaration for a reworded needle is not accepted",
        d.origin("ZID: ", body).is_none() && d.stale().len() == 1,
    );
    let mut d = Declarations::new(&[("a.rs", bare.as_str())]);
    rows.expect(
        "a foreign kind the barrier's own file never names is not accepted",
        d.origin("ZID:", "fn x() {}\n").is_none(),
    );
    let mut d = Declarations::new(&[("lib.rs", bare.as_str())]);
    rows.expect(
        "a declaration in another file of the crate covers a barrier here",
        d.origin("ZID:", body).as_deref() == Some("zenohd"),
    );
    let unrelated = format!("{head}{}", concat!(" -- `a/b", ".rs` @ `unrelated text`\n"));
    let mut d = Declarations::new(&[("a.rs", unrelated.as_str())]);
    rows.expect(
        "a citation sharing no text with the needle is not accepted",
        d.origin("ZID:", body).is_none(),
    );
    let pd = concat!(
        "// barrier-producer: crates/x/src/a",
        ".rs @ \"listening on {} ({})\" for \"(unixpipe)\"\n"
    );
    let fake = |_: &str| Some(vec!["wz accept: listening on {} ({})".to_string()]);
    let mut d = Declarations::new(&[("a.rs", pd)]);
    rows.expect(
        "a producer declaration the template covers is accepted",
        d.producer("(unixpipe)", &fake) && d.stale().is_empty(),
    );
    let mut d = Declarations::new(&[("a.rs", pd)]);
    rows.expect(
        "a producer declaration is bound to ITS needle, not any it could cover",
        !d.producer("Listener added: tcp/127.0.0.1:", &fake) && d.stale().len() == 1,
    );
    let mut d = Declarations::new(&[(
        "a.rs",
        concat!(
            "// barrier-producer: crates/x/src/a",
            ".rs @ \"listening on {} ({})\" for \"(unixsock) x y\"\n"
        ),
    )]);
    let moved = |_: &str| Some(vec!["listening on {} ({})x".to_string()]);
    rows.expect(
        "a declaration whose template no longer covers its needle is stale",
        !d.producer("(unixsock) x y", &moved) && d.stale().len() == 1,
    );
    let mut d = Declarations::new(&[("a.rs", pd)]);
    let reworded = |_: &str| Some(vec!["reworded {}".to_string()]);
    rows.expect(
        "a producer file that lacks the template is not accepted",
        !d.producer("(unixpipe)", &reworded),
    );
    // A declaration with no barrier behind it fails the whole gate.
    let stale_text = concat!(
        "// barrier-origin: zenohd \"Gone:\"\nfn wait_for_substring(file: &mut File, ",
        "needle: &str, t: u64) {}\nfn t() { wait_for_substring(&mut f, \"kept\", 1); }\n"
    );
    let stale_src = Src::new("crates/c/tests/s.rs", stale_text);
    let none = |_: &str| -> Option<Vec<String>> { None };
    let (findings, _pop) = grade(
        std::slice::from_ref(&stale_src),
        &fixture_producers(&["a kept line"], "rust"),
        &[(stale_src.path.as_str(), stale_text)],
        &none,
    );
    rows.expect(
        "a stale declaration is a finding even when every needle is covered",
        findings.len() == 1 && findings[0].contains("stale"),
    );
    let empty = report(&[], &Population::default());
    rows.report.stdout.push_str(&empty.stdout);
    rows.report.stderr.push_str(&empty.stderr);
    rows.expect("an empty population is exit 2, not green", empty.code == 2);
}

fn selftest() -> Report {
    let mut rows = Rows::default();
    literal_rows(&mut rows);
    reader_rows(&mut rows);
    declaration_rows(&mut rows);
    let mut report = rows.report;
    report.code = u8::from(!rows.failed.is_empty());
    report
}

struct BarrierNeedleGate;

pub const GATE: &dyn Gate = &BarrierNeedleGate;

impl Gate for BarrierNeedleGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify barrier_needle_gate")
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

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("  FAIL barrier-needle: cannot read the tree ({e})")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own argv reading: exactly one of `--check` and `--selftest`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report =
                    Report::refused("usage: wz-verify barrier_needle_gate --check | --selftest");
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "barrier_needle_gate");
    }

    /// The search reads no crate of the zenoh family, whose words are upstream's; a declaration
    /// may name one, and a crate of test support stays no producer to either.
    #[test]
    fn barrier_needle_gate_reads_a_family_crate_for_a_declaration_alone() {
        let line = "fn f() { error!(\"Error inserting {} : {} - {}\", k, v, e); }\n";
        let corpus = Corpus::in_memory([
            ("crates/wz-zenoh/src/api/admin.rs", line),
            ("crates/wz-host-test-support/src/lib.rs", line),
        ]);
        let read = |rel: &str| producer_literals(&corpus, rel);
        assert!(!is_producer_source("crates/wz-zenoh/src/api/admin.rs"));
        assert!(read("crates/wz-host-test-support/src/lib.rs").is_none());
        let named = |krate: &str| {
            format!(
                "// barrier-producer: crates/{krate} @ \"Error inserting {{}} : {{}} - {{}}\" for \
                 \" - Error inserting \"\n"
            )
        };
        let family = named("wz-zenoh/src/api/admin.rs");
        let mut d = Declarations::new(&[("a.rs", family.as_str())]);
        assert!(d.producer(" - Error inserting ", &read) && d.stale().is_empty());
        let support = named("wz-host-test-support/src/lib.rs");
        let mut d = Declarations::new(&[("a.rs", support.as_str())]);
        assert!(!d.producer(" - Error inserting ", &read));
    }

    fn run_rows(group: fn(&mut Rows)) -> Rows {
        let mut rows = Rows::default();
        group(&mut rows);
        rows
    }

    #[test]
    fn barrier_needle_gate_reads_literals_and_templates() {
        let rows = run_rows(literal_rows);
        assert!(rows.failed.is_empty(), "{}", rows.report.stdout);
    }

    #[test]
    fn barrier_needle_gate_derives_wrappers_and_reads_needles() {
        let rows = run_rows(reader_rows);
        assert!(rows.failed.is_empty(), "{}", rows.report.stdout);
    }

    #[test]
    fn barrier_needle_gate_binds_declarations_to_their_needles() {
        let rows = run_rows(declaration_rows);
        assert!(rows.failed.is_empty(), "{}", rows.report.stdout);
        assert!(rows
            .report
            .stderr
            .starts_with("  FAIL barrier-needle: a population is EMPTY (needles 0, empty producer classes ['rust', 'c'])"));
    }

    #[test]
    fn barrier_needle_gate_selftest_prints_every_row() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report
                .stdout
                .lines()
                .filter(|l| l.starts_with("  selftest "))
                .count(),
            42
        );
        assert!(report
            .stdout
            .contains("  barrier-needle: 0 needle(s) at 1 wait fn(s) (0 derived wrapper(s))"));
    }

    #[test]
    fn barrier_needle_gate_offsets_survive_a_wide_character() {
        let text = format!(
            "{WAIT_DEF}{}",
            "fn t() {\n    let s = \"\u{e9}\u{e9}\";\n    wait_for_substring(&mut f, \"after \u{e9}\", 5);\n}\n"
        );
        let src = Src::new("crates/c/tests/w.rs", &text);
        assert_eq!(src.lit().len(), src.code().len());
        let one = std::slice::from_ref(&src);
        let (sites, unresolved, _f, _e) = Tree::new(one).needle_sites();
        assert!(unresolved.is_empty());
        assert_eq!(texts_of(&sites), ["after \u{e9}"]);
        assert_eq!(sites[0].0.line, 4);
    }

    /// Red when a barrier behind a wait another test file declares goes unread: by its name, by an
    /// `as` name, by its module's, or with a `const` of that file for its needle. A file that
    /// declares a fn of the same name means its own.
    #[test]
    fn barrier_needle_gate_reads_a_wait_a_test_file_imports_from_another() {
        let files = "crates/c/tests/it/files";
        let corpus = Corpus::in_memory([
            (
                "crates/c/src/lib.rs".to_string(),
                "pub fn wait_for_substring(file: &mut File, needle: &str, t: u64) {}\n".to_string(),
            ),
            ("crates/c/tests/it/main.rs".to_string(), "mod files;\n".to_string()),
            (
                format!("{files}/mod.rs"),
                "mod as_name;\nmod by_module;\nmod by_name;\nmod own;\n\
                 #[path = \"../../system/files/waits.rs\"]\nmod waits;\n"
                    .to_string(),
            ),
            (
                "crates/c/tests/system/files/waits.rs".to_string(),
                "pub const READY: &str = \"the const text\";\n\
                 pub fn until_said(f: &mut File, line: &str) { wait_for_substring(f, line, 5); }\n"
                    .to_string(),
            ),
            (
                format!("{files}/by_name.rs"),
                "use super::waits::{until_said, READY};\n\
                 fn t() { until_said(&mut f, \"by name\"); until_said(&mut f, READY); }\n"
                    .to_string(),
            ),
            (
                format!("{files}/as_name.rs"),
                "use crate::files::waits::until_said as said;\n\
                 fn t() { said(&mut f, \"by another name\"); }\n"
                    .to_string(),
            ),
            (
                format!("{files}/by_module.rs"),
                "use super::waits;\nfn t() { waits::until_said(&mut f, \"by module\"); }\n"
                    .to_string(),
            ),
            (
                format!("{files}/own.rs"),
                "use super::waits::READY;\nfn until_said(f: &mut File, line: &str) {}\n\
                 fn t() { until_said(&mut f, \"no barrier\"); wait_for_substring(&mut f, READY, 5); }\n"
                    .to_string(),
            ),
        ]);
        let loaded = load_tree(&corpus).unwrap();
        let (sites, unresolved, forwarded, echo) = Tree::new(&loaded.srcs).needle_sites();
        let mut read: Vec<(&str, &str)> = sites
            .iter()
            .map(|(site, text)| {
                let file = site.path.rsplit('/').next().unwrap();
                (file, text.as_str())
            })
            .collect();
        read.sort_unstable();
        assert_eq!(
            read,
            [
                ("as_name.rs", "by another name"),
                ("by_module.rs", "by module"),
                ("by_name.rs", "by name"),
                ("by_name.rs", "the const text"),
                ("own.rs", "the const text"),
            ]
        );
        assert!(unresolved.is_empty(), "{unresolved:?}");
        assert_eq!((forwarded, echo), (1, 0));
    }

    #[test]
    fn barrier_needle_gate_names_its_usage() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        for argv in [
            vec![],
            vec!["--check".to_string(), "--selftest".to_string()],
            vec!["-h".to_string()],
        ] {
            let report = GATE.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify barrier_needle_gate --check | --selftest\n"
            );
            assert!(report.stdout.is_empty());
        }
    }
}
