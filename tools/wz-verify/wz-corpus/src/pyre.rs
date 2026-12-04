// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Python's `re` on top of `fancy_regex`: a pattern is written as the Python source writes it and
//! translated, so `\w`, `\s`, `\b`, `$` and the classes mean what they mean to Python (`\s` is
//! `str.isspace`, `\w` a letter, a number or `_`, `$` without MULTILINE also before a final
//! newline). `match`, `fullmatch`, `search`, `findall`, `finditer` and `sub` keep Python's
//! anchoring and group rules.
//!
//! The flags are Python's (`I`, `M`, `S`, `X`, `A`, combined with `|`), passed to [`Re::new`]
//! or stated inline at the pattern's start; a scoped group such as `(?i:...)` is the engine's.
//! One difference: under `A | I` the engines fold case by Unicode's rules, where Python folds
//! only ASCII letters (`k` matches KELVIN SIGN here, not in Python).
//!
//! No `\b` runs on the backtracking VM where it can be helped. A pattern the regex crate can
//! write (no lookaround, no backreference) runs there with the crate's own `\b` on a text whose
//! characters the crate calls word characters exactly where Python's `\w` does, which is every
//! ASCII text; on any other text a pattern that starts with a literal beside a `\b` is searched
//! by each place the literal occurs, its boundaries checked with Python's `\w`, the rest
//! anchored there on the crate. No look-behind runs on the VM where it can be helped either: a
//! pattern whose top-level branches the crate can write once a fixed-width look-behind that
//! opens one of them is taken off is searched branch by branch, each look-behind checked on the
//! characters before the place the crate found. A `$` outside MULTILINE is `\z` to the crate on
//! a text that does not end in a newline. What remains runs on fancy_regex's VM and fails closed.
//!
//! A search fails closed. An engine that cannot complete a search (fancy_regex's backtracking
//! VM past its limit) is never read as "no match": each `try_` method hands the error back,
//! naming the pattern and the file ([`reading`]), and the method without the prefix panics
//! with that message, so a gate that cannot read a file refuses instead of passing.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::fmt;
use std::sync::OnceLock;

use fancy_regex::Regex;
use regex_syntax::hir::{Class, ClassUnicode, Hir, HirKind};

use crate::tree::{Error, Result};

/// The characters Python's `\s` matches in a str pattern, as a class.
const SPACE: &str = r"[\t\n\x0B\x0C\r\x1C-\x1F \x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}]";
/// The characters Python's `\w` matches in a str pattern, `str.isalnum()` or `_`, as a class.
/// CPython 3.12 reads Unicode 15.0 and the regex crate a later version, so the letters and
/// numbers are those Unicode 15.0 had assigned; `pyre/cpython-3.12-word.txt` is CPython's own
/// answer for every code point.
const WORD: &str = r"[\p{L}\p{N}_&&\p{Age=15.0}]";
/// `\d`, `str.isdecimal()`, of Unicode 15.0 as well (`pyre/cpython-3.12-decimal.txt`).
const DIGIT: &str = r"[\p{Nd}&&\p{Age=15.0}]";
/// The same three under `re.ASCII`.
const ASCII_SPACE: &str = r"[\t\n\x0B\x0C\r ]";
const ASCII_WORD: &str = r"[A-Za-z0-9_]";
const ASCII_DIGIT: &str = r"[0-9]";

/// Python's flags a pattern is compiled with (`re.I | re.M` is `I | M`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// `re.IGNORECASE`.
    pub ignorecase: bool,
    /// `re.MULTILINE`.
    pub multiline: bool,
    /// `re.DOTALL`.
    pub dotall: bool,
    /// `re.VERBOSE`: whitespace outside a class and a `#` comment are not the pattern.
    pub verbose: bool,
    /// `re.ASCII`: `\w`, `\W`, `\b`, `\B`, `\d`, `\D`, `\s` and `\S` read ASCII only.
    pub ascii: bool,
}

impl Flags {
    const fn of(
        ignorecase: bool,
        multiline: bool,
        dotall: bool,
        verbose: bool,
        ascii: bool,
    ) -> Flags {
        Flags {
            ignorecase,
            multiline,
            dotall,
            verbose,
            ascii,
        }
    }

    /// The classes of `\w`, `\s` and `\d` under these flags.
    fn word(self) -> &'static str {
        if self.ascii {
            ASCII_WORD
        } else {
            WORD
        }
    }

    fn space(self) -> &'static str {
        if self.ascii {
            ASCII_SPACE
        } else {
            SPACE
        }
    }

    fn digit(self) -> &'static str {
        if self.ascii {
            ASCII_DIGIT
        } else {
            DIGIT
        }
    }
}

impl std::ops::BitOr for Flags {
    type Output = Flags;

    fn bitor(self, other: Flags) -> Flags {
        Flags {
            ignorecase: self.ignorecase || other.ignorecase,
            multiline: self.multiline || other.multiline,
            dotall: self.dotall || other.dotall,
            verbose: self.verbose || other.verbose,
            ascii: self.ascii || other.ascii,
        }
    }
}

/// `re.I`.
pub const I: Flags = Flags::of(true, false, false, false, false);
/// `re.M`.
pub const M: Flags = Flags::of(false, true, false, false, false);
/// `re.S`.
pub const S: Flags = Flags::of(false, false, true, false, false);
/// `re.X`.
pub const X: Flags = Flags::of(false, false, false, true, false);
/// `re.A`.
pub const A: Flags = Flags::of(false, false, false, false, true);
/// `re.M | re.S`.
pub const MS: Flags = Flags::of(false, true, true, false, false);
/// No flag.
pub const NONE: Flags = Flags::of(false, false, false, false, false);

/// One compiled Python pattern.
#[derive(Debug)]
pub struct Re {
    pattern: String,
    flags: Flags,
    search: Regex,
    anchored: Regex,
    full: Regex,
    groups: usize,
    /// The pattern as the regex crate writes it, with its own `\b` and `\B` and `$` as `\z`;
    /// none when it needs the backtracking VM (a lookaround, a backreference).
    native: Option<Native>,
    /// Whether the pattern has a `\b` or `\B`.
    bounds: bool,
    /// Whether the pattern has a `$` outside MULTILINE.
    dollar: bool,
    /// A pattern that starts with a literal a `\b` stands beside, searched by that literal.
    literal: Option<Literal>,
    /// A pattern the regex crate cannot write whole because a top-level branch opens with a
    /// fixed-width look-behind: each branch on the crate, its look-behind checked by hand.
    branches: Option<Vec<Branch>>,
}

/// A pattern on the regex crate: a search, and its match and fullmatch.
#[derive(Debug)]
struct Native {
    search: regex::Regex,
    anchored: regex::Regex,
    full: regex::Regex,
}

impl Native {
    fn new(rust: &str) -> Option<Native> {
        let build = |p: String| regex::Regex::new(&p).ok();
        Some(Native {
            search: build(rust.to_string())?,
            anchored: build(format!(r"\A(?:{rust})"))?,
            full: build(format!(r"\A(?:{rust})\z"))?,
        })
    }

    fn regex(&self, anchor: Anchor) -> &regex::Regex {
        match anchor {
            Anchor::Search => &self.search,
            Anchor::Start => &self.anchored,
            Anchor::Full => &self.full,
        }
    }
}

/// `[\b] LIT [\b] REST`: each place `LIT` occurs is a candidate, its boundaries are checked
/// with Python's `\w`, and `LIT REST` runs on the regex crate from there.
#[derive(Debug)]
struct Literal {
    lit: String,
    lead: bool,
    trail: bool,
    rest: Native,
}

/// One top-level branch of a pattern: an optional look-behind that opens it and the rest of it,
/// which the regex crate runs.
#[derive(Debug)]
struct Branch {
    behind: Option<Behind>,
    rest: Native,
    /// The number of groups of the branches before this one: its group `i` is the pattern's
    /// group `offset + i`.
    offset: usize,
    /// Whether the rest has a `\b` or `\B`, which is the crate's and Python's alike only on a
    /// text whose words agree.
    bounds: bool,
}

/// `(?<=X)` or `(?<!X)`, with `X` a run of atoms of one character each.
#[derive(Debug)]
struct Behind {
    negative: bool,
    /// The number of characters `X` reads.
    width: usize,
    /// `\A(?:X)\z`, on the regex crate.
    test: regex::Regex,
}

impl Behind {
    fn new(negative: bool, inner: &str, width: usize, flags: Flags) -> Option<Behind> {
        let (rust, _) = translate(inner, flags, true);
        Some(Behind {
            negative,
            width,
            test: regex::Regex::new(&format!(r"\A(?:{rust})\z")).ok()?,
        })
    }

    /// Whether the look-behind holds at byte `at` of `text`: a text with fewer characters
    /// before `at` than it reads fails a positive one and passes a negative one.
    fn holds(&self, text: &str, at: usize) -> bool {
        let before = &text[..at];
        let start = before
            .char_indices()
            .rev()
            .nth(self.width - 1)
            .map(|(i, _)| i);
        let reads = start.is_some_and(|start| self.test.is_match(&before[start..]));
        reads != self.negative
    }
}

/// Where a match may lie: anywhere from a position, at the start, or over the whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    Search,
    Start,
    Full,
}

/// How one text is searched: on the regex crate, by a literal, branch by branch past a
/// look-behind, or on the backtracking VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Native,
    Literal,
    Branches,
    Fancy,
}

/// One match: group 0 and the numbered groups.
#[derive(Clone, Debug)]
pub struct Caps<'t> {
    spans: Vec<Option<(usize, usize)>>,
    text: &'t str,
}

impl<'t> Caps<'t> {
    pub fn start(&self) -> usize {
        self.spans[0].map(|s| s.0).unwrap_or(0)
    }

    pub fn end(&self) -> usize {
        self.spans[0].map(|s| s.1).unwrap_or(0)
    }

    /// `m.group(i)`: None when the group did not take part.
    pub fn get(&self, i: usize) -> Option<&'t str> {
        self.spans
            .get(i)
            .copied()
            .flatten()
            .map(|(a, b)| &self.text[a..b])
    }

    /// `m.group(i)` of a group that always takes part.
    pub fn g(&self, i: usize) -> &'t str {
        self.get(i).unwrap_or("")
    }

    pub fn whole(&self) -> &'t str {
        self.g(0)
    }
}

/// Whether CPython 3.12's `str.isalnum` calls a character alphanumeric.
pub fn unicode_alnum(c: char) -> bool {
    c != '_' && in_class(word_class(false), c)
}

/// The class of Python's `\w` (`ascii`: under `re.ASCII`) as the regex crate's syntax reads it.
fn word_class(ascii: bool) -> &'static ClassUnicode {
    static UNICODE: OnceLock<ClassUnicode> = OnceLock::new();
    static ASCII: OnceLock<ClassUnicode> = OnceLock::new();
    let (cell, source) = if ascii {
        (&ASCII, ASCII_WORD)
    } else {
        (&UNICODE, WORD)
    };
    cell.get_or_init(|| class_of(source))
}

/// One of this module's fixed classes, read by the regex crate's syntax.
fn class_of(source: &str) -> ClassUnicode {
    match regex_syntax::parse(source).map(Hir::into_kind) {
        Ok(HirKind::Class(Class::Unicode(class))) => class,
        other => panic!("the class {source:?} reads as {other:?}"),
    }
}

/// Whether `class` holds `c`.
fn in_class(class: &ClassUnicode, c: char) -> bool {
    class
        .ranges()
        .binary_search_by(|range| {
            if range.end() < c {
                Ordering::Less
            } else if range.start() > c {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        })
        .is_ok()
}

/// Whether `c` is a word character to Python's `\w` (ASCII only under `re.ASCII`).
fn is_word(c: char, ascii: bool) -> bool {
    in_class(word_class(ascii), c)
}

/// Whether Python's `\b` holds at byte `at` of `text`.
fn boundary(text: &str, at: usize, ascii: bool) -> bool {
    let before = text[..at]
        .chars()
        .next_back()
        .is_some_and(|c| is_word(c, ascii));
    let after = text[at..].chars().next().is_some_and(|c| is_word(c, ascii));
    before != after
}

/// Whether every character of `text` is a word character to the regex crate's `\w` exactly
/// when it is one to Python's, so the crate's `\b` is Python's on it.
fn words_agree(text: &str, ascii: bool) -> bool {
    static UNICODE: OnceLock<regex::Regex> = OnceLock::new();
    static ASCII: OnceLock<regex::Regex> = OnceLock::new();
    if text.is_ascii() {
        return true;
    }
    let differ = if ascii {
        ASCII.get_or_init(|| {
            regex::Regex::new(&format!(r"[\w--{ASCII_WORD}]")).expect("a fixed class compiles")
        })
    } else {
        UNICODE.get_or_init(|| {
            regex::Regex::new(&format!(r"[\w--{WORD}]|[{WORD}--\w]"))
                .expect("a fixed class compiles")
        })
    };
    !differ.is_match(text)
}

thread_local! {
    /// The file a search of this thread reads, when its caller said ([`reading`]).
    static SOURCE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Run `f` with `path` named as the file its searches read, so a search that cannot be
/// completed names the file as well as the pattern.
pub fn reading<T>(path: &str, f: impl FnOnce() -> T) -> T {
    let before = SOURCE.with(|source| source.replace(Some(path.to_string())));
    let out = f();
    SOURCE.with(|source| *source.borrow_mut() = before);
    out
}

impl Re {
    /// The pattern as Python source writes it, with the flags passed to `re.compile` (inline
    /// flags at its start are read as well).
    pub fn new(pattern: &str, flags: Flags) -> Re {
        Re::compile(pattern, flags, None)
    }

    /// [`Re::new`] with the backtracking VM's limit set, as a test sets it to reach the limit.
    #[cfg(test)]
    fn with_backtrack_limit(pattern: &str, flags: Flags, limit: usize) -> Re {
        Re::compile(pattern, flags, Some(limit))
    }

    fn compile(pattern: &str, flags: Flags, backtrack_limit: Option<usize>) -> Re {
        let (body, flags) = leading_flags(pattern, flags);
        let (rust, _) = translate(body, flags, false);
        let (native, dollar) = translate(body, flags, true);
        let bounds = has_bound(body);
        let build = |p: String| {
            let mut builder = fancy_regex::RegexBuilder::new(&p);
            if let Some(limit) = backtrack_limit {
                builder.backtrack_limit(limit);
            }
            builder.build().unwrap_or_else(|e| {
                panic!("the pattern {pattern:?} (as {p:?}) does not compile: {e}")
            })
        };
        let search = build(rust.clone());
        let groups = search.captures_len() - 1;
        let native = Native::new(&native);
        let branches = if native.is_none() {
            branch_plan(body, flags)
        } else {
            None
        };
        Re {
            pattern: pattern.to_string(),
            flags,
            anchored: build(format!(r"\A(?:{rust})")),
            full: build(format!(r"\A(?:{rust})\z")),
            search,
            groups,
            native,
            bounds,
            dollar,
            literal: if bounds {
                literal_plan(body, flags)
            } else {
                None
            },
            branches,
        }
    }

    /// How `text` is searched. The regex crate's `\b` is Python's on a text whose characters
    /// it calls word characters exactly where Python does, and `$` is `\z` on a text that does
    /// not end in a newline; elsewhere a pattern that starts with a literal beside a `\b` is
    /// searched by that literal; a pattern whose branches open with a look-behind is searched
    /// branch by branch when the crate can run each branch's rest on the text; any other runs
    /// on the backtracking VM.
    fn plan(&self, text: &str) -> Plan {
        if self.dollar && text.ends_with('\n') {
            return Plan::Fancy;
        }
        let agree = || words_agree(text, self.flags.ascii);
        if self.native.is_some() && (!self.bounds || agree()) {
            return Plan::Native;
        }
        if let Some(branches) = &self.branches {
            if branches.iter().all(|branch| !branch.bounds) || agree() {
                return Plan::Branches;
            }
        }
        if self.literal.is_some() {
            return Plan::Literal;
        }
        Plan::Fancy
    }

    /// The pattern as it was written.
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Why a search of `text` could not be completed: the engine's error, never "no match".
    fn refusal(&self, text: &str, e: impl fmt::Display) -> Error {
        let source = SOURCE.with(|source| source.borrow().clone());
        let source = source.unwrap_or_else(|| format!("a text of {} byte(s)", text.len()));
        Error::new(format!(
            "{source}: the pattern {:?} cannot be searched: {e}",
            self.pattern
        ))
    }

    /// The value of a search, or a panic that names the pattern and the file: a search that
    /// cannot be completed is no answer.
    fn answer<T>(result: Result<T>) -> T {
        result.unwrap_or_else(|e| panic!("pyre: {e}"))
    }

    fn found<'t>(text: &'t str, found: &regex::Captures) -> Caps<'t> {
        let spans = (0..found.len())
            .map(|i| found.get(i).map(|m| (m.start(), m.end())))
            .collect();
        Caps { spans, text }
    }

    fn fancy<'t>(&self, anchor: Anchor, text: &'t str, at: usize) -> Result<Option<Caps<'t>>> {
        let re = match anchor {
            Anchor::Search => &self.search,
            Anchor::Start => &self.anchored,
            Anchor::Full => &self.full,
        };
        let found = re
            .captures_from_pos(text, at)
            .map_err(|e| self.refusal(text, e))?;
        Ok(found.map(|found| {
            let spans = (0..found.len())
                .map(|i| found.get(i).map(|m| (m.start(), m.end())))
                .collect();
            Caps { spans, text }
        }))
    }

    /// The match of `LIT REST` at the first place from `at` where `LIT` occurs with its
    /// boundaries and `LIT REST` matches.
    fn by_literal<'t>(
        &self,
        plan: &Literal,
        anchor: Anchor,
        text: &'t str,
        at: usize,
    ) -> Option<Caps<'t>> {
        let ascii = self.flags.ascii;
        let holds = |pos: usize| {
            (!plan.lead || boundary(text, pos, ascii))
                && (!plan.trail || boundary(text, pos + plan.lit.len(), ascii))
        };
        if anchor != Anchor::Search {
            if !text.starts_with(&plan.lit) || !holds(0) {
                return None;
            }
            return plan
                .rest
                .regex(anchor)
                .captures(text)
                .map(|c| Re::found(text, &c));
        }
        let mut from = at;
        while from <= text.len() {
            let pos = from + text[from..].find(&plan.lit)?;
            if !holds(pos) {
                from = pos + text[pos..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            // Leftmost-first: no match of `LIT REST` starts before the one found from here.
            let found = plan.rest.search.captures_at(text, pos)?;
            let start = found.get(0).map_or(pos, |m| m.start());
            if start == pos {
                return Some(Re::found(text, &found));
            }
            from = start;
        }
        None
    }

    /// The match Python's leftmost-first search gives over the branches: the leftmost place
    /// where a branch matches with its look-behind holding, the first such branch in order
    /// there. A place where the rest matches and the look-behind fails is no match of the
    /// branch, which is searched again from the next character.
    fn by_branches<'t>(
        &self,
        branches: &[Branch],
        anchor: Anchor,
        text: &'t str,
        at: usize,
    ) -> Option<Caps<'t>> {
        let caps = |branch: &Branch, found: &regex::Captures| {
            let mut spans = vec![None; self.groups + 1];
            spans[0] = found.get(0).map(|m| (m.start(), m.end()));
            let slots = spans[branch.offset + 1..].iter_mut();
            for (slot, group) in slots.zip(found.iter().skip(1)) {
                *slot = group.map(|m| (m.start(), m.end()));
            }
            Caps { spans, text }
        };
        let holds = |branch: &Branch, pos: usize| {
            branch
                .behind
                .as_ref()
                .is_none_or(|behind| behind.holds(text, pos))
        };
        if anchor != Anchor::Search {
            return branches.iter().find_map(|branch| {
                if !holds(branch, 0) {
                    return None;
                }
                let found = branch.rest.regex(anchor).captures(text)?;
                Some(caps(branch, &found))
            });
        }
        let mut best: Option<Caps<'t>> = None;
        for branch in branches {
            let mut from = at;
            while from <= text.len() {
                let Some(found) = branch.rest.search.captures_at(text, from) else {
                    break;
                };
                let start = found.get(0).map_or(from, |m| m.start());
                if holds(branch, start) {
                    if best.as_ref().is_none_or(|b| start < b.start()) {
                        best = Some(caps(branch, &found));
                    }
                    break;
                }
                from = start + text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
        best
    }

    fn find<'t>(
        &self,
        plan: Plan,
        anchor: Anchor,
        text: &'t str,
        at: usize,
    ) -> Result<Option<Caps<'t>>> {
        match (plan, &self.native, &self.literal) {
            (Plan::Native, Some(native), _) => Ok(native
                .regex(anchor)
                .captures_at(text, at)
                .map(|c| Re::found(text, &c))),
            (Plan::Literal, _, Some(literal)) => Ok(self.by_literal(literal, anchor, text, at)),
            (Plan::Branches, ..) => match &self.branches {
                Some(branches) => Ok(self.by_branches(branches, anchor, text, at)),
                None => self.fancy(anchor, text, at),
            },
            _ => self.fancy(anchor, text, at),
        }
    }

    /// `re.search`; an error when the engine cannot complete it.
    pub fn try_search<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(self.plan(text), Anchor::Search, text, 0)
    }

    /// `pattern.search(text, pos, endpos)` with byte offsets on character boundaries: the text
    /// ends at `endpos`, a match starts at `pos` or after it, and an assertion at a match's
    /// start reads the text before `pos`, as Python's does; an error when the engine cannot
    /// complete it.
    pub fn try_search_in<'t>(
        &self,
        text: &'t str,
        pos: usize,
        endpos: usize,
    ) -> Result<Option<Caps<'t>>> {
        let text = &text[..endpos.min(text.len())];
        if pos > text.len() {
            return Ok(None);
        }
        self.find(self.plan(text), Anchor::Search, text, pos)
    }

    /// `re.match`; an error when the engine cannot complete it.
    pub fn try_match<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(self.plan(text), Anchor::Start, text, 0)
    }

    /// `re.fullmatch`; an error when the engine cannot complete it.
    pub fn try_fullmatch<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(self.plan(text), Anchor::Full, text, 0)
    }

    /// `re.finditer`: an empty match moves the search one character on; an error when the
    /// engine cannot complete it.
    pub fn try_finditer<'t>(&self, text: &'t str) -> Result<Vec<Caps<'t>>> {
        let plan = self.plan(text);
        let mut out = Vec::new();
        let mut at = 0;
        while at <= text.len() {
            let Some(m) = self.find(plan, Anchor::Search, text, at)? else {
                break;
            };
            let (s, e) = (m.start(), m.end());
            at = if e == s {
                e + text[e..].chars().next().map(char::len_utf8).unwrap_or(1)
            } else {
                e
            };
            out.push(m);
        }
        Ok(out)
    }

    /// `re.findall` of a pattern with no group or one; an error when the engine cannot
    /// complete it.
    pub fn try_findall(&self, text: &str) -> Result<Vec<String>> {
        assert!(
            self.groups <= 1,
            "findall of a pattern with several groups returns tuples"
        );
        Ok(self
            .try_finditer(text)?
            .iter()
            .map(|m| m.g(self.groups).to_string())
            .collect())
    }

    /// `re.sub` with a function; an error when the engine cannot complete it.
    pub fn try_sub(&self, text: &str, mut repl: impl FnMut(&Caps) -> String) -> Result<String> {
        let mut out = String::new();
        let mut last = 0;
        for m in self.try_finditer(text)? {
            out.push_str(&text[last..m.start()]);
            out.push_str(&repl(&m));
            last = m.end();
        }
        out.push_str(&text[last..]);
        Ok(out)
    }

    /// `re.search`. A search the engine cannot complete panics with the pattern and the file
    /// (`try_search` hands the error back instead).
    pub fn search<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::answer(self.try_search(text))
    }

    /// `pattern.search(text, pos, endpos)`; panics as [`Re::search`] does.
    pub fn search_in<'t>(&self, text: &'t str, pos: usize, endpos: usize) -> Option<Caps<'t>> {
        Re::answer(self.try_search_in(text, pos, endpos))
    }

    /// `re.match`; panics as [`Re::search`] does.
    pub fn match_<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::answer(self.try_match(text))
    }

    /// `re.fullmatch`; panics as [`Re::search`] does.
    pub fn fullmatch<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::answer(self.try_fullmatch(text))
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.search(text).is_some()
    }

    /// `re.finditer`; panics as [`Re::search`] does.
    pub fn finditer<'t>(&self, text: &'t str) -> Vec<Caps<'t>> {
        Re::answer(self.try_finditer(text))
    }

    /// `re.findall` of a pattern with no group or one: the whole match, or the group; panics
    /// as [`Re::search`] does.
    pub fn findall(&self, text: &str) -> Vec<String> {
        Re::answer(self.try_findall(text))
    }

    /// `re.sub` with a function; panics as [`Re::search`] does.
    pub fn sub(&self, text: &str, repl: impl FnMut(&Caps) -> String) -> String {
        Re::answer(self.try_sub(text, repl))
    }

    /// `re.sub` with a fixed text; panics as [`Re::search`] does.
    pub fn sub_str(&self, text: &str, with: &str) -> String {
        self.sub(text, |_| with.to_string())
    }
}

/// The characters CPython 3.12's `re.escape` escapes; every other character stands for itself
/// unescaped, and an escaped `<` or `>` would be read as a word boundary by the engines.
const ESCAPED: &str = "()[]{}?*+-|^$\\.&~# \t\n\r\x0B\x0C";

/// `re.escape` of a text placed in a pattern this module translates, as CPython 3.12 escapes
/// it: a backslash before each character of its special set, and nothing else.
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if ESCAPED.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A character Python reads literally after a backslash, written so the engines read it as
/// that character too (they read `\<` and `\>` as word boundaries).
fn literal(c: char, out: &mut String) {
    out.push_str(&format!("\\x{{{:X}}}", c as u32));
}

fn leading_flags(pattern: &str, mut flags: Flags) -> (&str, Flags) {
    let mut body = pattern;
    while let Some(rest) = body.strip_prefix("(?") {
        let Some(close) = rest.find(')') else { break };
        let letters = &rest[..close];
        if letters.is_empty() || !letters.chars().all(|c| "aimsux".contains(c)) {
            break;
        }
        for c in letters.chars() {
            match c {
                'a' => flags.ascii = true,
                'i' => flags.ignorecase = true,
                'm' => flags.multiline = true,
                's' => flags.dotall = true,
                'x' => flags.verbose = true,
                // `u` is a str pattern's default.
                _ => {}
            }
        }
        body = &rest[close + 1..];
    }
    (body, flags)
}

/// The index of the `}` when the `{` at `i` starts a repetition (`{n}`, `{n,}`, `{,m}`, `{n,m}`).
fn repetition(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    let mut digits = 0;
    let mut comma = false;
    while j < chars.len() {
        match chars[j] {
            c if c.is_ascii_digit() => digits += 1,
            ',' if !comma => comma = true,
            '}' => return if digits > 0 { Some(j) } else { None },
            _ => return None,
        }
        j += 1;
    }
    None
}

/// The pattern as the engines write it. `native` writes it for the regex crate: `\b` and `\B` as
/// its own, and a `$` outside MULTILINE as `\z`; the second value says whether there was one.
fn translate(pattern: &str, flags: Flags, native: bool) -> (String, bool) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut dollar = false;
    let (word, space, digit) = (flags.word(), flags.space(), flags.digit());
    let mut out = String::new();
    if flags.ignorecase {
        out.push_str("(?i)");
    }
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            // sre_parse's WHITESPACE, and a comment to the end of its line.
            ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C' if flags.verbose => i += 1,
            '#' if flags.verbose => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '\\' => {
                let Some(&n) = chars.get(i + 1) else {
                    out.push_str(r"\\");
                    i += 1;
                    continue;
                };
                match n {
                    'w' => out.push_str(word),
                    'W' => out.push_str(&format!("[^{word}]")),
                    's' => out.push_str(space),
                    'S' => out.push_str(&format!("[^{space}]")),
                    'd' => out.push_str(digit),
                    'D' => out.push_str(&format!("[^{digit}]")),
                    'b' if native => out.push_str(r"\b"),
                    'B' if native => out.push_str(r"\B"),
                    'b' => {
                        out.push_str(&format!("(?:(?<={word})(?!{word})|(?<!{word})(?={word}))"))
                    }
                    'B' => {
                        out.push_str(&format!("(?:(?<={word})(?={word})|(?<!{word})(?!{word}))"))
                    }
                    'Z' => out.push_str(r"\z"),
                    n if n.is_ascii() && !n.is_ascii_alphanumeric() => literal(n, &mut out),
                    n if n.is_ascii() => {
                        out.push('\\');
                        out.push(n);
                    }
                    n => out.push(n),
                }
                i += 2;
            }
            '[' => i = class(&chars, i, &mut out, flags),
            '$' => {
                out.push_str(if flags.multiline {
                    "(?m:$)"
                } else if native {
                    dollar = true;
                    r"\z"
                } else {
                    r"(?=\n?\z)"
                });
                i += 1;
            }
            '^' => {
                out.push_str(if flags.multiline { "(?m:^)" } else { r"\A" });
                i += 1;
            }
            '.' => {
                out.push_str(if flags.dotall { "(?s:.)" } else { "." });
                i += 1;
            }
            '{' => {
                if let Some(end) = repetition(&chars, i) {
                    let body: String = chars[i..=end].iter().collect();
                    out.push_str(&body.replacen("{,", "{0,", 1));
                    i = end + 1;
                } else {
                    out.push_str(r"\{");
                    i += 1;
                }
            }
            '}' => {
                out.push_str(r"\}");
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    (out, dollar)
}

/// The index after the escape, class or character at `i` of a pattern's source.
fn skip_atom(chars: &[char], i: usize) -> usize {
    match chars[i] {
        '\\' => (i + 2).min(chars.len()),
        '[' => {
            let mut j = i + 1;
            if chars.get(j) == Some(&'^') {
                j += 1;
            }
            // A `]` first in a class is a member.
            if chars.get(j) == Some(&']') {
                j += 1;
            }
            while j < chars.len() && chars[j] != ']' {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            (j + 1).min(chars.len())
        }
        _ => i + 1,
    }
}

/// Whether the source has a `\b` or `\B` outside a class.
fn has_bound(pattern: &str) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && matches!(chars.get(i + 1), Some('b' | 'B')) {
            return true;
        }
        i = skip_atom(&chars, i);
    }
    false
}

/// `[\b] LIT [\b] REST` read from a pattern's source, with at least one `\b`: `LIT` the longest
/// run of literal characters no quantifier applies to, `REST` free of `\b`, `\B` and a top-level
/// `|`, and `LIT REST` written for the regex crate. None for any other pattern, and under
/// IGNORECASE or VERBOSE, where the literal is not the text it matches.
fn literal_plan(pattern: &str, flags: Flags) -> Option<Literal> {
    if flags.ignorecase || flags.verbose {
        return None;
    }
    let chars: Vec<char> = pattern.chars().collect();
    let bound = |i: usize| chars.get(i) == Some(&'\\') && chars.get(i + 1) == Some(&'b');
    let lead = bound(0);
    let mut i = if lead { 2 } else { 0 };
    // Each literal character, and where its source starts.
    let mut lit: Vec<(char, usize)> = Vec::new();
    while i < chars.len() {
        match chars[i] {
            '.' | '^' | '$' | '*' | '+' | '?' | '{' | '}' | '[' | ']' | '|' | '(' | ')' => break,
            '\\' => match chars.get(i + 1) {
                Some(&n) if n.is_ascii() && !n.is_ascii_alphanumeric() => {
                    lit.push((n, i));
                    i += 2;
                }
                _ => break,
            },
            c => {
                lit.push((c, i));
                i += 1;
            }
        }
    }
    let quantified = match chars.get(i) {
        Some('*' | '+' | '?') => true,
        Some('{') => repetition(&chars, i).is_some(),
        _ => false,
    };
    if quantified {
        i = lit.pop()?.1;
    }
    if lit.is_empty() {
        return None;
    }
    let trail = !quantified && bound(i);
    if !lead && !trail {
        return None;
    }
    let rest_at = if trail { i + 2 } else { i };
    let rest: String = chars[rest_at..].iter().collect();
    let rest_chars: Vec<char> = rest.chars().collect();
    let mut depth = 0usize;
    let mut j = 0;
    while j < rest_chars.len() {
        match rest_chars[j] {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => return None,
            '\\' if matches!(rest_chars.get(j + 1), Some('b' | 'B')) => return None,
            _ => {}
        }
        j = skip_atom(&rest_chars, j);
    }
    let lit: String = lit.into_iter().map(|(c, _)| c).collect();
    let (rust, _) = translate(&format!("{}{rest}", escape(&lit)), flags, true);
    Some(Literal {
        lit,
        lead,
        trail,
        rest: Native::new(&rust)?,
    })
}

/// A VERBOSE pattern's source without the whitespace and the `#` comments `sre_parse` skips:
/// outside a class and not escaped.
fn plain(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C' => i += 1,
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            _ => {
                let next = skip_atom(&chars, i);
                out.extend(&chars[i..next]);
                i = next;
            }
        }
    }
    out
}

/// The top-level alternatives of a pattern's source, in order.
fn alternatives(pattern: &str) -> Vec<String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = vec![String::new()];
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let next = skip_atom(&chars, i);
        match chars[i] {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                out.push(String::new());
                i = next;
                continue;
            }
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.extend(&chars[i..next]);
        }
        i = next;
    }
    out
}

/// The `(?<=X)` or `(?<!X)` that opens a branch, when `X` is a run of atoms that each read
/// one character (a character, an escape of one, a class, `.`): whether it is negative, `X`,
/// its width, and the rest of the branch.
fn leading_behind(branch: &str) -> Option<(bool, &str, usize, &str)> {
    let negative = match branch.get(..4)? {
        "(?<=" => false,
        "(?<!" => true,
        _ => return None,
    };
    let chars: Vec<char> = branch.chars().collect();
    let mut i = 4;
    let mut width = 0;
    while i < chars.len() && chars[i] != ')' {
        match chars[i] {
            '(' | '|' | '*' | '+' | '?' | '{' | '^' | '$' => return None,
            '\\' => match chars.get(i + 1) {
                Some(&n) if !n.is_ascii_alphanumeric() || "wWsSdDntrfva".contains(n) => {}
                _ => return None,
            },
            _ => {}
        }
        i = skip_atom(&chars, i);
        width += 1;
    }
    if i >= chars.len() || width == 0 {
        return None;
    }
    let close: usize = chars[..i].iter().map(|c| c.len_utf8()).sum();
    Some((negative, &branch[4..close], width, &branch[close + 1..]))
}

/// The branches of a pattern the regex crate cannot write whole, when at least one opens with a
/// fixed-width look-behind and the crate can write every branch past it. None for any other
/// pattern.
fn branch_plan(body: &str, flags: Flags) -> Option<Vec<Branch>> {
    let source = if flags.verbose {
        plain(body)
    } else {
        body.to_string()
    };
    let flags = Flags {
        verbose: false,
        ..flags
    };
    let mut branches = Vec::new();
    let mut offset = 0;
    for alternative in alternatives(&source) {
        let (behind, rest) = match leading_behind(&alternative) {
            Some((negative, inner, width, rest)) => {
                (Some(Behind::new(negative, inner, width, flags)?), rest)
            }
            None => (None, alternative.as_str()),
        };
        let native = Native::new(&translate(rest, flags, true).0)?;
        let groups = native.search.captures_len() - 1;
        branches.push(Branch {
            behind,
            bounds: has_bound(rest),
            rest: native,
            offset,
        });
        offset += groups;
    }
    branches
        .iter()
        .any(|branch| branch.behind.is_some())
        .then_some(branches)
}

/// A character class from the `[` at `i`; the index after its `]`.
fn class(chars: &[char], mut i: usize, out: &mut String, flags: Flags) -> usize {
    let (word, space, digit) = (flags.word(), flags.space(), flags.digit());
    out.push('[');
    i += 1;
    if chars.get(i) == Some(&'^') {
        out.push('^');
        i += 1;
    }
    let mut first = true;
    while i < chars.len() {
        let c = chars[i];
        if c == ']' && !first {
            out.push(']');
            return i + 1;
        }
        let at_start = first;
        first = false;
        match c {
            '\\' => {
                let n = chars.get(i + 1).copied().unwrap_or('\\');
                match n {
                    'w' => out.push_str(word),
                    's' => out.push_str(space),
                    'd' => out.push_str(digit),
                    'W' => out.push_str(&format!("[^{word}]")),
                    'S' => out.push_str(&format!("[^{space}]")),
                    'D' => out.push_str(&format!("[^{digit}]")),
                    // In a class `\b` is a backspace.
                    'b' => literal('\u{8}', out),
                    n if n.is_ascii() && !n.is_ascii_alphanumeric() => literal(n, out),
                    n => {
                        out.push('\\');
                        out.push(n);
                    }
                }
                i += 2;
            }
            '-' => {
                let edge = at_start || matches!(chars.get(i + 1), Some(']') | None);
                out.push_str(if edge { r"\-" } else { "-" });
                i += 1;
            }
            '[' | '&' | '~' | ']' => {
                out.push('\\');
                out.push(c);
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    panic!("a [ class is not closed in a pattern of this module");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pyre_dollar_without_multiline_also_matches_before_a_final_newline() {
        assert!(Re::new("a$", NONE).search("xa\n").is_some());
        assert!(Re::new("a$", NONE).search("a\nb").is_none());
        assert!(Re::new("^b$", M).search("a\nb\nc").is_some());
    }

    #[test]
    fn pyre_classes_follow_python() {
        let r = Re::new(r"[\w.-]+", NONE);
        assert_eq!(r.findall("ab-c.d e_f"), vec!["ab-c.d", "e_f"]);
        assert!(Re::new(r"\s", NONE).search("\x1c").is_some());
        assert!(Re::new(r"(?<![\w/.-])cargo", NONE)
            .search("xcargo")
            .is_none());
        assert!(Re::new(r"\bcd\s", NONE).search("x; cd a").is_some());
        assert!(Re::new(r"\$\{?([A-Za-z_]\w*)\}?", NONE)
            .fullmatch("${crate}")
            .is_some());
        let quoted = Re::new(r#"(["']?)([A-Za-z]+)\1"#, NONE);
        assert_eq!(
            quoted.fullmatch("'ab'").map(|m| m.g(2).to_string()),
            Some("ab".into())
        );
        assert!(quoted.fullmatch("'ab").is_none());
        assert!(Re::new(r#"[^\s"';&|)]+"#, NONE).fullmatch("a&b").is_none());
        assert!(Re::new(r"'''(?:(?!''').)*'''", NONE)
            .fullmatch("'''x'''")
            .is_some());
        assert!(Re::new(&escape("a.b-c/d"), NONE)
            .fullmatch("a.b-c/d")
            .is_some());
    }

    /// The ranges of a CPython reference table (`pyre/*.txt`): `XXXX..YYYY` a line, `#` notes.
    fn reference(table: &str) -> Vec<(u32, u32)> {
        let hex = |h: &str| u32::from_str_radix(h, 16).expect("a hex code point");
        table
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| {
                let (lo, hi) = line.split_once("..").expect("a range");
                (hex(lo), hex(hi))
            })
            .collect()
    }

    fn ranges(class: &ClassUnicode) -> Vec<(u32, u32)> {
        class
            .ranges()
            .iter()
            .map(|range| (u32::from(range.start()), u32::from(range.end())))
            .collect()
    }

    // The tables are CPython 3.12's own answers for every code point.
    #[test]
    fn pyre_word_and_digit_are_cpython_312s_for_every_code_point() {
        let word = reference(include_str!("pyre/cpython-3.12-word.txt"));
        assert_eq!(ranges(word_class(false)), word);
        let decimal = reference(include_str!("pyre/cpython-3.12-decimal.txt"));
        assert_eq!(ranges(&class_of(DIGIT)), decimal);
        let listed = |c: u32| {
            word.binary_search_by(|&(lo, hi)| {
                if hi < c {
                    Ordering::Less
                } else if lo > c {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            })
            .is_ok()
        };
        for c in (0..=0x10FFFF).filter_map(char::from_u32) {
            let code = u32::from(c);
            assert_eq!(is_word(c, false), listed(code), "U+{code:04X}");
            assert_eq!(unicode_alnum(c), c != '_' && listed(code), "U+{code:04X}");
        }
        assert_eq!(
            ranges(word_class(true)),
            [(0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)]
        );
        // Letters and digits Unicode 15.1 and 16.0 added, which CPython 3.12 does not know.
        for later in ["\u{2EBF0}", "\u{1C89}", "\u{11BC0}"] {
            assert!(Re::new(r"\w", NONE).search(later).is_none(), "{later:?}");
            assert!(Re::new(r"[\w]", NONE).search(later).is_none(), "{later:?}");
            assert!(Re::new(r"\W", NONE).search(later).is_some(), "{later:?}");
        }
        assert!(Re::new(r"\d", NONE).search("\u{11BF0}").is_none());
        assert!(Re::new(r"[^\d]", NONE).search("\u{11BF0}").is_some());
        assert!(Re::new(r"\d", NONE).search("\u{663}").is_some());
    }

    #[test]
    fn pyre_an_engine_limit_is_an_error_never_no_match() {
        // Nested repetitions the backtracking VM runs (the atomic group keeps the pattern off
        // the automaton) exhaust a backtrack limit of 1; the text holds the `y` the VM's
        // seek would otherwise find missing.
        let re = Re::with_backtrack_limit(r"(x+x+)+(?>y)", NONE, 1);
        assert!(Re::with_backtrack_limit("ab", NONE, 50)
            .search("xab")
            .is_some());
        let text = "xxxxxxxxxxy";
        let refused = re.try_search(text).unwrap_err().to_string();
        assert!(refused.contains("(x+x+)+(?>y)"), "{refused}");
        assert!(refused.starts_with("a text of 11 byte(s): "), "{refused}");
        let named = reading("crates/x/src/lib.rs", || re.try_finditer(text));
        let named = named.unwrap_err().to_string();
        assert!(
            named.starts_with("crates/x/src/lib.rs: the pattern"),
            "{named}"
        );
        assert!(re.try_sub(text, |_| String::new()).is_err());
        assert!(re.try_match(text).is_err());
        let panicked = std::panic::catch_unwind(|| re.search(text)).unwrap_err();
        let said = panicked
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(said.starts_with("pyre: a text of 11 byte(s): "), "{said}");
    }

    #[test]
    fn pyre_escape_is_cpythons_and_matches_its_text_exactly() {
        assert_eq!(escape("wz->pico"), r"wz\->pico");
        assert_eq!(escape("a b#c&d~e"), r"a\ b\#c\&d\~e");
        assert_eq!(escape("<>!@%'\"_/,;:=`"), "<>!@%'\"_/,;:=`");
        assert_eq!(escape("\t\n\x0b"), "\\\t\\\n\\\x0b");
        assert_eq!(
            escape("(a)[b]{c}?*+|^$.\\"),
            r"\(a\)\[b\]\{c\}\?\*\+\|\^\$\.\\"
        );
        let mut texts: Vec<String> = (0x20u8..0x7f).map(|b| (b as char).to_string()).collect();
        texts.extend(
            [
                "\t",
                "\n",
                "\r",
                "\x0b",
                "\x0c",
                "\u{e9}",
                "\u{65e5}",
                "\u{1f600}",
                "\u{17f}",
            ]
            .map(String::from),
        );
        texts.push((0x20u8..0x7f).map(|b| b as char).collect());
        texts.push("wz->pico <x> a\\b".to_string());
        for text in &texts {
            let re = Re::new(&escape(text), NONE);
            let found = re.fullmatch(text).map(|m| m.whole());
            assert_eq!(
                found,
                Some(text.as_str()),
                "escape({text:?}) = {:?}",
                escape(text)
            );
            assert!(re.search(&format!("x{text}x")).is_some(), "{text:?}");
            assert!(re.fullmatch(&format!("{text}{text}")).is_none(), "{text:?}");
        }
    }

    #[test]
    fn pyre_an_escaped_character_and_a_class_backspace_are_literals() {
        assert!(Re::new(r"a\<b\>", NONE).fullmatch("a<b>").is_some());
        assert!(Re::new(r"[\]\-\\]+", NONE).fullmatch("]-\\").is_some());
        assert!(Re::new(r"[\b]", NONE).fullmatch("\u{8}").is_some());
        assert!(Re::new(r"[\b]", NONE).fullmatch("b").is_none());
    }

    #[test]
    fn pyre_flags_follow_python() {
        assert!(Re::new("abc", I).fullmatch("AbC").is_some());
        assert!(Re::new("abc", NONE).fullmatch("AbC").is_none());
        assert!(Re::new("(?i)abc", NONE).fullmatch("ABC").is_some());
        assert!(Re::new("x(?i:b)", NONE).fullmatch("xB").is_some());
        assert!(Re::new("^b$", I | M).search("a\nB\nc").is_some());
        assert_eq!(
            I | M,
            Flags {
                ignorecase: true,
                multiline: true,
                ..NONE
            }
        );
        assert!(Re::new("a.b", S).fullmatch("a\nb").is_some());
        assert!(Re::new("a.b", NONE).fullmatch("a\nb").is_none());
        let verbose = "a b  # a comment\n  c [ #]+ \\ d \\#";
        let re = Re::new(verbose, X);
        assert!(re.fullmatch("abc #  d#").is_some());
        assert!(Re::new(&format!("(?x){verbose}"), NONE)
            .fullmatch("abc# d#")
            .is_some());
        assert!(Re::new(verbose, NONE).fullmatch("abc #  d#").is_none());
        assert!(Re::new(r"\w+", NONE).fullmatch("\u{e9}t\u{e9}").is_some());
        assert!(Re::new(r"\w+", A).fullmatch("\u{e9}t\u{e9}").is_none());
        assert!(Re::new(r"(?a)[\w]+", NONE).fullmatch("\u{e9}").is_none());
        assert!(Re::new(r"\d", A).fullmatch("\u{663}").is_none());
        assert!(Re::new(r"\d", NONE).fullmatch("\u{663}").is_some());
        assert!(Re::new(r"\s", A).fullmatch("\u{a0}").is_none());
        assert!(Re::new(r"\S", A).fullmatch("\u{a0}").is_some());
        assert!(Re::new(r"\bx", A).search("\u{e9}x").is_some());
        assert!(Re::new(r"\bx", NONE).search("\u{e9}x").is_none());
    }

    /// Two megabytes and more of filler before the one definition.
    fn past_two_megabytes(filler: &str) -> String {
        let mut text = filler.repeat(2 * 1024 * 1024 / filler.len() + 1);
        text.push_str("\nfn found_it(x: u8) {}\n");
        text
    }

    #[test]
    fn pyre_a_match_past_two_megabytes_is_found() {
        let re = Re::new(r"\bfn\s+(\w+)", NONE);
        let ascii = past_two_megabytes("let x = 1; // xfn _fn notfn\n");
        assert!(ascii.len() > 2 * 1024 * 1024);
        assert_eq!(re.plan(&ascii), Plan::Native);
        let found = re.try_search(&ascii).unwrap().expect("found");
        assert_eq!(found.g(1), "found_it");
        assert_eq!(re.try_finditer(&ascii).unwrap().len(), 1);
        // A combining mark is a word character to the regex crate and not to Python, so this
        // text is searched by the literal.
        let marked = past_two_megabytes("let x\u{301} = 1; // xfn _fn\n");
        assert_eq!(re.plan(&marked), Plan::Literal);
        let found = re.try_search(&marked).unwrap().expect("found");
        assert_eq!(found.g(1), "found_it");
        assert_eq!(re.try_finditer(&marked).unwrap().len(), 1);
    }

    #[test]
    fn pyre_a_word_boundary_refuses_xfn_underscore_fn_and_notconst() {
        let fun = Re::new(r"\bfn\b", NONE);
        let konst = Re::new(r"\bconst\b", NONE);
        for refused in ["xfn", "_fn", "fn_", "fn2", "\u{e9}fn"] {
            assert!(fun.search(refused).is_none(), "{refused:?}");
        }
        assert!(konst.search("notconst").is_none());
        assert!(konst.search("constant").is_none());
        assert_eq!(fun.search("(fn)").map(|m| m.start()), Some(1));
        assert_eq!(konst.search("notconst; const").map(|m| m.start()), Some(10));
        // Python's \w and the regex crate's disagree on these: U+0301 is no word character to
        // Python, SUPERSCRIPT TWO is one.
        assert_eq!(fun.plan("\u{301}fn"), Plan::Literal);
        assert_eq!(fun.search("\u{301}fn").map(|m| m.start()), Some(2));
        assert!(fun.search("\u{b2}fn").is_none());
        assert!(fun.match_("fn x").is_some());
        assert!(fun.match_("fnx").is_none());
        assert!(fun.fullmatch("fn").is_some());
        // No literal to search by: the backtracking VM, which reads Python's \w.
        let after = Re::new(r"\w\b", NONE);
        assert_eq!(after.plan("a\u{301}"), Plan::Fancy);
        assert_eq!(after.search("a\u{301}").map(|m| m.end()), Some(1));
        assert_eq!(after.plan("ab"), Plan::Native);
    }

    #[test]
    fn pyre_a_dollar_and_a_literal_plan_keep_pythons_answers() {
        let end = Re::new(r"\bfn$", NONE);
        assert_eq!(end.plan("a fn"), Plan::Native);
        assert!(end.search("a fn").is_some());
        assert_eq!(end.plan("a fn\n"), Plan::Fancy);
        assert!(end.search("a fn\n").is_some());
        assert!(end.search("a fn\nb").is_none());
        // A quantifier takes the literal's last character: `fo` is the literal of `\bfoo?`.
        let opt = Re::new(r"\bfoo?x", NONE);
        assert_eq!(opt.search("\u{301}fox").map(|m| m.whole()), Some("fox"));
        assert_eq!(opt.search("\u{301}foox").map(|m| m.whole()), Some("foox"));
        // Overlapping occurrences: the leftmost match wins, as Python's search gives it.
        let rep = Re::new(r"\baa+b", NONE);
        assert_eq!(rep.search("\u{301} aaab").map(|m| m.start()), Some(3));
        // A top-level alternative is no literal plan.
        let alt = Re::new(r"\bfn|x", NONE);
        assert!(alt.literal.is_none());
        assert_eq!(alt.search("\u{301}yx").map(|m| m.whole()), Some("x"));
    }

    fn starts(re: &Re, texts: &[&str]) -> Vec<Option<usize>> {
        texts
            .iter()
            .map(|text| re.search(text).map(|m| m.start()))
            .collect()
    }

    // Each expected value is CPython 3.12's answer to the same call.
    #[test]
    fn pyre_a_leading_look_behind_is_searched_branch_by_branch() {
        let grown = Re::new(r"(?<![A-Za-z0-9_.])sent\s*\.\s*(?:push|pop)\s*\(", NONE);
        let text = "state.sent.push(1);\nsent .push(2);\n";
        assert_eq!(grown.plan(text), Plan::Branches);
        assert_eq!(
            grown.search(text).map(|m| (m.start(), m.end())),
            Some((20, 31))
        );
        let alt = Re::new(r"(?<!x)(a)b|(a)", NONE);
        let found = alt.search("xab").expect("found");
        assert_eq!((found.start(), found.end()), (1, 2));
        assert_eq!((found.get(1), found.get(2)), (None, Some("a")));
        let found = alt.search("ab").expect("found");
        assert_eq!((found.start(), found.end()), (0, 2));
        assert_eq!((found.get(1), found.get(2)), (Some("a"), None));
        let first = Re::new(r"(?<=a)b|ab", NONE);
        assert_eq!(
            first.search("ab").map(|m| (m.start(), m.end())),
            Some((0, 2))
        );
        let two = Re::new(r"(?<=\.\w)x", NONE);
        assert_eq!(two.plan("a.bx"), Plan::Branches);
        assert_eq!(
            starts(&two, &["a.bx", "abx", "x", ".bx"]),
            [Some(3), None, None, Some(2)]
        );
        let neg = Re::new(r"(?<!\w)z", NONE);
        assert_eq!(
            starts(&neg, &["z", "az z", "\u{e9}z"]),
            [Some(0), Some(3), None]
        );
        let folded = Re::new(r"(?<![a-z])X", I);
        assert_eq!(starts(&folded, &["Ax x", "1x"]), [Some(3), Some(1)]);
        let anchored = Re::new(r"(?<!a)b|bc", NONE);
        assert!(anchored.fullmatch("bc").is_some());
        assert_eq!(anchored.match_("bc").map(|m| m.whole()), Some("b"));
        assert!(anchored.match_("ab").is_none());
        // Not fixed-width, or a rest the crate cannot write: the backtracking VM.
        for vm in [r"(?<=a|bc)x", r"(?<=a+)x", r"(?<=a)b(?=c)", r"(?<=\b)x"] {
            assert!(Re::new(vm, NONE).branches.is_none(), "{vm}");
        }
        assert_eq!(
            Re::new(r"(?<=a)b(?=c)", NONE)
                .search("abc")
                .map(|m| m.start()),
            Some(1)
        );
    }

    #[test]
    fn pyre_a_verbose_look_behind_alternation_keeps_pythons_answers() {
        let id_read = Re::new(
            r#"(?x)
    \.ext_id\(\)                                   # entry.ext_id()
  | (?<![\w.])(?:[\w:]+::)?ext_id\(                # ext_id(header), X::ext_id(e)
  | \w*header\w*(?:\(\))?\s*&\s*
      (?:0x0?[fF]\b|15\b|(?:EXT_)?ID_MASK\b)       # header & 0x0F
    "#,
            NONE,
        );
        assert_eq!(id_read.plan("a.ext_id(h)"), Plan::Branches);
        let texts = [
            "e.ext_id()",
            "a::ext_id(h)",
            "a.ext_id(h)",
            "next_id(h)",
            "header & 0xF",
            "self.header() & EXT_ID_MASK;",
            "header & 0x0Fu8",
            "header & 155",
            "x = a.b::ext_id(y)",
            "\u{e9}ext_id(h)",
        ];
        let spans: Vec<_> = texts
            .iter()
            .map(|text| id_read.search(text).map(|m| (m.start(), m.end())))
            .collect();
        assert_eq!(
            spans,
            [
                Some((1, 10)),
                Some((0, 10)),
                None,
                None,
                Some((0, 12)),
                Some((5, 27)),
                None,
                None,
                Some((9, 16)),
                None,
            ]
        );
    }

    #[test]
    fn pyre_a_look_behind_past_two_megabytes_never_reaches_the_vm() {
        // A backtrack limit of 1 makes any search the VM ran an error.
        let re = Re::with_backtrack_limit(r"(?<![\w.])found_it\s*\(", NONE, 1);
        let mut text = "x.found_it(1); afound_it(2);\n".repeat(80_000);
        assert!(text.len() > 2 * 1024 * 1024);
        assert!(re.try_search(&text).unwrap().is_none());
        text.push_str("fn found_it(x: u8) {}\n");
        assert_eq!(re.plan(&text), Plan::Branches);
        let found = re.try_search(&text).unwrap().expect("found");
        assert_eq!(found.start(), text.len() - 19);
        assert_eq!(re.try_finditer(&text).unwrap().len(), 1);
    }

    #[test]
    fn pyre_search_in_reads_before_pos_and_ends_at_endpos() {
        let grown = Re::new(r"(?<![A-Za-z0-9_.])sent\s*\.\s*(?:push|pop)\s*\(", NONE);
        let text = "state.sent.push(1);\nsent .push(2);\n";
        assert!(grown.search_in(text, 0, 25).is_none());
        assert!(grown.search_in(text, 21, text.len()).is_none());
        assert_eq!(
            grown.search_in(text, 20, text.len()).map(|m| m.start()),
            Some(20)
        );
        assert_eq!(
            Re::new(r"(?<=a)b", NONE)
                .search_in("ab", 1, 2)
                .map(|m| m.start()),
            Some(1)
        );
        assert_eq!(
            Re::new(r"ab$", NONE)
                .search_in("abc", 0, 2)
                .map(|m| m.start()),
            Some(0)
        );
        assert!(Re::new(r"^b", NONE).search_in("ab", 1, 2).is_none());
        assert_eq!(
            Re::new(r"(?m)^b", NONE)
                .search_in("a\nb", 2, 3)
                .map(|m| m.start()),
            Some(2)
        );
        assert!(Re::new("a", NONE).search_in("aa", 2, 1).is_none());
    }

    #[test]
    fn pyre_match_and_fullmatch_anchor_as_python_does() {
        let r = Re::new("ab|abc", NONE);
        assert_eq!(r.match_("abcd").map(|m| m.end()), Some(2));
        assert!(r.fullmatch("abc").is_some());
        assert!(r.match_("xab").is_none());
    }
}
