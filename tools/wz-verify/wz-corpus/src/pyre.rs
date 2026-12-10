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
//! A pattern the regex crate's syntax can read (no lookaround, no backreference) runs on its
//! automata, built from its syntax tree with Python's `\b`, `\B` and `$` written out with no
//! look-around (`bound`), so no text sends it anywhere else. A pattern whose top-level branches
//! the crate can read once a fixed-width look-behind that opens one of them is taken off is
//! searched branch by branch, each look-behind checked on the characters before the place the
//! automata found. What remains (a lookaround the crate cannot state, a backreference, a
//! boundary `bound` cannot place) runs on fancy_regex's VM.
//!
//! A search fails closed. An engine that cannot complete a search (fancy_regex's backtracking
//! VM past its limit) is never read as "no match": each `try_` method hands the error back,
//! naming the pattern and the file ([`reading`]), and the method without the prefix panics
//! with that message, so a gate that cannot read a file refuses instead of passing.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::fmt;
use std::sync::OnceLock;

use fancy_regex::{Regex, RegexInput};
use regex_automata::util::captures::Captures;
use regex_automata::{meta, Anchored, Input};
use regex_syntax::hir::{Class, ClassUnicode, Hir, HirKind, Look, Repetition};

use bound::{Bounds, Ctx};

mod bound;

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
    search: Regex,
    anchored: Regex,
    full: Regex,
    groups: usize,
    /// The pattern on the regex crate's automata; none when it needs the backtracking VM (a
    /// lookaround, a backreference, a boundary `bound` cannot place).
    native: Option<Native>,
    /// A pattern the regex crate cannot read whole because a top-level branch opens with a
    /// fixed-width look-behind: each branch on the crate, its look-behind checked by hand.
    branches: Option<Vec<Branch>>,
    /// For a pattern on the VM, an automaton whose matches start at least wherever the
    /// pattern's do (`start_finder`): the VM's search runs anchored at those places only. None
    /// when the crate cannot read even that.
    starts: Option<meta::Regex>,
}

/// Group 0 and the numbered groups of a match, each a span or none.
type Spans = Vec<Option<(usize, usize)>>;

/// A pattern on the regex crate's automata, built from its syntax tree with each group written
/// as two empty groups that mark it and Python's `\b`, `\B` and `$` written out (`bound`).
#[derive(Debug)]
struct Native {
    groups: usize,
    /// The match on an empty text, where CPython 3.12's `\B` never holds.
    on_empty: Option<Spans>,
    search: Reads,
    full: meta::Regex,
    longer: Longer,
}

/// A pattern compiled for a search from any place.
#[derive(Debug)]
struct Reads {
    /// The pattern after the start of the text, or after any character when it reads none
    /// before its match.
    at_start: meta::Regex,
    /// When it reads the character before its match: behind a lead that consumes it.
    lead: Option<Lead>,
}

/// A pattern behind a lead: a word character, another, or (from the start) the start itself,
/// then the empty group that marks where its match starts.
#[derive(Debug)]
struct Lead {
    from_start: meta::Regex,
    /// The lead without the start of the text, for a search from a later place.
    later: meta::Regex,
}

/// Where Python's finditer looks after an empty match: a match at the same place that
/// consumes.
#[derive(Debug)]
enum Longer {
    /// The pattern tries its empty paths last, so there is none.
    Nothing,
    /// The pattern's paths that consume.
    Consuming(Box<Reads>),
    /// Paths the rewrite cannot write apart.
    Unwritten,
}

fn build(hir: &Hir) -> Option<meta::Regex> {
    meta::Regex::builder().build_from_hir(hir).ok()
}

/// The match of `re` from `from` (`anchored`: the one that starts there).
fn run(re: &meta::Regex, text: &str, from: usize, anchored: bool) -> Option<Captures> {
    let input = Input::new(text)
        .span(from..text.len())
        .anchored(if anchored {
            Anchored::Yes
        } else {
            Anchored::No
        });
    let mut found = re.create_captures();
    re.search_captures(&input, &mut found);
    found.is_match().then_some(found)
}

/// The pattern's source as the regex crate's syntax reads it, when it can.
fn syntax_tree(source: &str, flags: Flags) -> Option<Hir> {
    regex_syntax::parse(&translate(source, flags, Dialect::Tree)).ok()
}

/// An automaton whose matches start at least wherever the pattern's do on the VM: the pattern
/// with its look-arounds and boundaries read as true and its backreferences as any text. None
/// when the crate cannot read even that (an atomic group, a conditional).
fn start_finder(source: &str, flags: Flags) -> Option<meta::Regex> {
    let tree = regex_syntax::parse(&translate(source, flags, Dialect::Relaxed)).ok()?;
    build(&relaxed(&tree))
}

/// `hir` with each assertion that is not the crate's exactly (a boundary, a CRLF `$`, a
/// look-around group) read as true, and with no groups, which only finding starts needs.
fn relaxed(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Look(Look::Start | Look::End | Look::StartLF | Look::EndLF) => hir.clone(),
        HirKind::Look(_) => Hir::empty(),
        HirKind::Capture(group)
            if group
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with(bound::AROUND_GROUP)) =>
        {
            Hir::empty()
        }
        HirKind::Capture(group) => relaxed(&group.sub),
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(relaxed).collect()),
        HirKind::Alternation(alts) => Hir::alternation(alts.iter().map(relaxed).collect()),
        HirKind::Repetition(rep) => Hir::repetition(Repetition {
            min: rep.min,
            max: rep.max,
            greedy: rep.greedy,
            sub: Box::new(relaxed(&rep.sub)),
        }),
        HirKind::Empty | HirKind::Literal(_) | HirKind::Class(_) => hir.clone(),
    }
}

impl Native {
    fn new(tree: &Hir, ascii: bool) -> Option<Native> {
        let (tree, arounds) = bound::arounds(tree)?;
        let groups = bound::groups(&tree);
        let marks = u32::try_from(groups).ok()?;
        let tree = bound::marked(&tree, marks);
        // Group `i` opens at mark `i` and closes at `marks + i`; then the match's start and end.
        let (start, end) = (2 * marks + 1, 2 * marks + 2);
        let bounds = Bounds::new(word_class(ascii), &arounds, end)?;
        let full = bounds.rewrite(&tree, Ctx::START, Ctx::END)?;
        let full = Hir::concat(vec![Hir::look(Look::Start), full, Hir::look(Look::End)]);
        let empty = bounds.rewrite(&bound::on_empty_text(&tree), Ctx::START, Ctx::END)?;
        let on_empty = run(&build(&empty)?, "", 0, true).and_then(|found| spans(groups, &found));
        let longer = if bound::empty_last(&tree) {
            Longer::Nothing
        } else {
            bounds
                .consuming(&tree)
                .and_then(|consuming| Reads::new(&bounds, &consuming, start))
                .map_or(Longer::Unwritten, |reads| {
                    Longer::Consuming(Box::new(reads))
                })
        };
        Some(Native {
            groups,
            on_empty,
            search: Reads::new(&bounds, &tree, start)?,
            full: build(&full)?,
            longer,
        })
    }

    /// The match of `anchor` from `at`, with Python's groups.
    fn find(&self, anchor: Anchor, text: &str, at: usize) -> Option<Spans> {
        if text.is_empty() {
            return self.on_empty.clone();
        }
        let found = match anchor {
            Anchor::Search => self.search.find(text, at, false),
            Anchor::Start => self.search.find(text, at, true),
            Anchor::Full => run(&self.full, text, at, true),
        }?;
        self.spans(&found)
    }

    /// The first path at `at` that consumes, `matched` saying the pattern's own first match
    /// there was empty; none when it cannot be written.
    fn longer(&self, text: &str, at: usize, matched: bool) -> Option<Option<Spans>> {
        match &self.longer {
            Longer::Nothing if matched => Some(None),
            Longer::Nothing => Some(
                self.find(Anchor::Start, text, at)
                    .filter(|spans| spans[0].is_some_and(|(start, end)| end > start)),
            ),
            Longer::Consuming(reads) => Some(
                reads
                    .find(text, at, true)
                    .and_then(|found| self.spans(&found)),
            ),
            Longer::Unwritten => None,
        }
    }

    fn spans(&self, found: &Captures) -> Option<Spans> {
        spans(self.groups, found)
    }
}

/// Python's spans of a match the automata found for a pattern of `groups` groups: the match
/// from its start mark to its end mark where it has them, each group from where it opens to
/// where it closes.
fn spans(groups: usize, found: &Captures) -> Option<Spans> {
    let whole = found.get_match()?;
    let start = found
        .get_group(2 * groups + 1)
        .map_or(whole.start(), |mark| mark.start);
    let end = found
        .get_group(2 * groups + 2)
        .map_or(whole.end(), |mark| mark.start);
    let mut spans = vec![Some((start, end))];
    spans.extend((1..=groups).map(|i| {
        let open = found.get_group(i)?;
        let close = found.get_group(groups + i)?;
        Some((open.start, close.start))
    }));
    Some(spans)
}

impl Reads {
    fn new(bounds: &Bounds, tree: &Hir, start: u32) -> Option<Reads> {
        let at_start = bounds.rewrite(tree, Ctx::START, Ctx::Outside)?;
        // The pattern after a character of each cell, the cells it reads alike taken together.
        let mut after: Vec<(ClassUnicode, Hir)> = Vec::new();
        for (cell, before) in bounds.leads() {
            let body = bounds.rewrite(tree, before, Ctx::Outside)?;
            match after.iter_mut().find(|(_, written)| *written == body) {
                Some((class, _)) => class.union(cell),
                None => after.push((cell.clone(), body)),
            }
        }
        if after.iter().all(|(_, body)| *body == at_start) {
            return Some(Reads {
                at_start: build(&at_start)?,
                lead: None,
            });
        }
        let behind: Vec<Hir> = after
            .into_iter()
            .filter(|(_, body)| body.properties().minimum_len().is_some())
            .map(|(class, body)| {
                Hir::concat(vec![
                    Hir::class(Class::Unicode(class)),
                    bound::mark(start),
                    body,
                ])
            })
            .collect();
        let mut from_start = vec![Hir::concat(vec![Hir::look(Look::Start), at_start.clone()])];
        from_start.extend(behind.iter().cloned());
        Some(Reads {
            at_start: build(&at_start)?,
            lead: Some(Lead {
                from_start: build(&Hir::alternation(from_start))?,
                later: build(&Hir::alternation(behind))?,
            }),
        })
    }

    /// The first match from `at` (`anchored`: the one that starts at `at`). A lead reads the
    /// character before `at`, so a later search starts there and the lead consumes it.
    fn find(&self, text: &str, at: usize, anchored: bool) -> Option<Captures> {
        match &self.lead {
            Some(lead) if at > 0 => {
                let back = text[..at].chars().next_back().map_or(0, char::len_utf8);
                run(&lead.later, text, at - back, anchored)
            }
            Some(lead) if !anchored => run(&lead.from_start, text, 0, false),
            _ => run(&self.at_start, text, at, anchored),
        }
    }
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
}

impl Branch {
    /// Whether the branch's look-behind, if it has one, holds at byte `at` of `text`.
    fn holds(&self, text: &str, at: usize) -> bool {
        self.behind
            .as_ref()
            .is_none_or(|behind| behind.holds(text, at))
    }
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
        let rust = translate(inner, flags, Dialect::Crate);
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

/// How a pattern is searched: on the regex crate's automata, branch by branch past a
/// look-behind, or on the backtracking VM.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Native,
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

    /// `m.span(i)`: None when the group did not take part.
    pub fn span(&self, i: usize) -> Option<(usize, usize)> {
        self.spans.get(i).copied().flatten()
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
        let rust = translate(body, flags, Dialect::Vm);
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
        let native = syntax_tree(body, flags).and_then(|tree| Native::new(&tree, flags.ascii));
        let branches = if native.is_none() {
            branch_plan(body, flags)
        } else {
            None
        };
        let starts = if native.is_none() && branches.is_none() {
            start_finder(body, flags)
        } else {
            None
        };
        Re {
            pattern: pattern.to_string(),
            anchored: build(format!(r"\A(?:{rust})")),
            full: build(format!(r"\A(?:{rust})\z")),
            search,
            groups,
            native,
            branches,
            starts,
        }
    }

    /// How the pattern is searched; the text never changes it.
    #[cfg(test)]
    fn plan(&self) -> Plan {
        if self.native.is_some() {
            Plan::Native
        } else if self.branches.is_some() {
            Plan::Branches
        } else {
            Plan::Fancy
        }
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

    fn fancy<'t>(&self, anchor: Anchor, text: &'t str, at: usize) -> Result<Option<Caps<'t>>> {
        let re = match anchor {
            Anchor::Search => match &self.starts {
                Some(starts) => return self.at_starts(starts, text, at),
                None => &self.search,
            },
            Anchor::Start => &self.anchored,
            Anchor::Full => &self.full,
        };
        self.vm(re, RegexInput::new(text).from_pos(at))
    }

    /// The VM's search from `at`, run anchored at each place a match of `starts` starts,
    /// leftmost first. Every match of the pattern starts at such a place, so the first place
    /// where the VM matches is the one its own search finds, with the same match; the VM's
    /// backtracking limit then bounds the work at one place, not over the whole text.
    fn at_starts<'t>(
        &self,
        starts: &meta::Regex,
        text: &'t str,
        at: usize,
    ) -> Result<Option<Caps<'t>>> {
        let mut from = at;
        while let Some(start) = starts.search(&Input::new(text).span(from..text.len())) {
            let start = start.start();
            let input = RegexInput::new(text).from_pos(start).anchored(true);
            if let Some(found) = self.vm(&self.search, input)? {
                return Ok(Some(found));
            }
            let Some(next) = text[start..].chars().next() else {
                break;
            };
            from = start + next.len_utf8();
        }
        Ok(None)
    }

    /// The VM's match for `input`; an error when it reaches its backtracking limit first.
    fn vm<'t>(&self, re: &Regex, input: RegexInput<'t, str>) -> Result<Option<Caps<'t>>> {
        let text = input.haystack();
        let found = re
            .captures_input(input)
            .map_err(|e| self.refusal(text, e))?;
        Ok(found.map(|found| {
            let spans = (0..found.len())
                .map(|i| found.get(i).map(|m| (m.start(), m.end())))
                .collect();
            Caps { spans, text }
        }))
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
        if anchor != Anchor::Search {
            return branches.iter().find_map(|branch| {
                if !branch.holds(text, at) {
                    return None;
                }
                let found = branch.rest.find(anchor, text, at)?;
                Some(self.branch_caps(branch, found, text))
            });
        }
        let mut best: Option<Caps<'t>> = None;
        for branch in branches {
            let mut from = at;
            while from <= text.len() {
                let Some(found) = branch.rest.find(Anchor::Search, text, from) else {
                    break;
                };
                let start = found[0].map_or(from, |(start, _)| start);
                if branch.holds(text, start) {
                    if best.as_ref().is_none_or(|b| start < b.start()) {
                        best = Some(self.branch_caps(branch, found, text));
                    }
                    break;
                }
                from = start + text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
        best
    }

    /// A branch's match as the pattern's: the branch's group `i` is the pattern's group
    /// `offset + i`.
    fn branch_caps<'t>(&self, branch: &Branch, found: Spans, text: &'t str) -> Caps<'t> {
        let mut spans = vec![None; self.groups + 1];
        spans[0] = found[0];
        let slots = spans[branch.offset + 1..].iter_mut();
        for (slot, group) in slots.zip(found.into_iter().skip(1)) {
            *slot = group;
        }
        Caps { spans, text }
    }

    fn find<'t>(&self, anchor: Anchor, text: &'t str, at: usize) -> Result<Option<Caps<'t>>> {
        if let Some(native) = &self.native {
            return Ok(native
                .find(anchor, text, at)
                .map(|spans| Caps { spans, text }));
        }
        if let Some(branches) = &self.branches {
            return Ok(self.by_branches(branches, anchor, text, at));
        }
        self.fancy(anchor, text, at)
    }

    /// After an empty match at `at`, the match Python's finditer takes at the same place: the
    /// first of the pattern's paths there that consumes, or none. The backtracking VM cannot
    /// read one, and a pattern on it moves one character on, which is Python's answer whenever
    /// its empty paths come last.
    fn longer<'t>(&self, text: &'t str, at: usize) -> Result<Option<Caps<'t>>> {
        let unwritten = || {
            self.refusal(
                text,
                "the match finditer takes after an empty one cannot be written for the automata",
            )
        };
        if let Some(native) = &self.native {
            let found = native.longer(text, at, true).ok_or_else(unwritten)?;
            return Ok(found.map(|spans| Caps { spans, text }));
        }
        for branch in self.branches.iter().flatten() {
            if !branch.holds(text, at) {
                continue;
            }
            if let Some(found) = branch.rest.longer(text, at, false).ok_or_else(unwritten)? {
                return Ok(Some(self.branch_caps(branch, found, text)));
            }
        }
        Ok(None)
    }

    /// `re.search`; an error when the engine cannot complete it.
    pub fn try_search<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(Anchor::Search, text, 0)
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
        self.find(Anchor::Search, text, pos)
    }

    /// `re.match`; an error when the engine cannot complete it.
    pub fn try_match<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(Anchor::Start, text, 0)
    }

    /// `re.fullmatch`; an error when the engine cannot complete it.
    pub fn try_fullmatch<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.find(Anchor::Full, text, 0)
    }

    /// `re.finditer`: a search starts where the match before it ends; after an empty match,
    /// a match at the same place must consume, else the search moves one character on. An
    /// error when the engine cannot complete it.
    pub fn try_finditer<'t>(&self, text: &'t str) -> Result<Vec<Caps<'t>>> {
        let mut out = Vec::new();
        let mut at = 0;
        let mut empty = false;
        while at <= text.len() {
            let mut found = if empty { self.longer(text, at)? } else { None };
            if found.is_none() {
                if empty {
                    at += text[at..].chars().next().map_or(1, char::len_utf8);
                    if at > text.len() {
                        break;
                    }
                }
                found = self.find(Anchor::Search, text, at)?;
            }
            let Some(m) = found else {
                break;
            };
            empty = m.start() == m.end();
            at = m.end();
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

/// What a translation is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialect {
    /// fancy_regex's VM, which runs Python's boundaries and look-arounds as they are.
    Vm,
    /// The regex crate: `\b` and `\B` as the crate's, and a `$` outside MULTILINE as the
    /// crate's CRLF `$`, which no Python pattern states.
    Crate,
    /// The crate's syntax tree, which `bound` rewrites: as for the crate, with each look-around a
    /// group named for it (`bound::AROUND_GROUP`).
    Tree,
    /// As `Tree`, with a backreference read as any text: a pattern with more matches than the
    /// VM's, for `start_finder`.
    Relaxed,
}

/// Any text, the superset `Dialect::Relaxed` writes for a backreference.
const ANY_TEXT: &str = "(?s:.*?)";

/// The pattern as `dialect` writes it.
fn translate(pattern: &str, flags: Flags, dialect: Dialect) -> String {
    let native = dialect != Dialect::Vm;
    let mut arounds = 0;
    let chars: Vec<char> = pattern.chars().collect();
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
                    '1'..='9' if dialect == Dialect::Relaxed => {
                        out.push_str(ANY_TEXT);
                        while chars.get(i + 2).is_some_and(char::is_ascii_digit) {
                            i += 1;
                        }
                    }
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
            '(' if dialect == Dialect::Relaxed && chars[i..].starts_with(&['(', '?', 'P', '=']) => {
                out.push_str(ANY_TEXT);
                let close = chars[i..].iter().position(|&c| c == ')');
                i = close.map_or(chars.len(), |close| i + close + 1);
            }
            '(' if matches!(dialect, Dialect::Tree | Dialect::Relaxed)
                && chars.get(i + 1) == Some(&'?') =>
            {
                let kind = match (chars.get(i + 2), chars.get(i + 3)) {
                    (Some('='), _) => Some(("ahead", 3)),
                    (Some('!'), _) => Some(("ahead.not", 3)),
                    (Some('<'), Some('=')) => Some(("behind", 4)),
                    (Some('<'), Some('!')) => Some(("behind.not", 4)),
                    _ => None,
                };
                match kind {
                    Some((kind, width)) => {
                        out.push_str(&format!("(?P<{}{kind}.{arounds}>", bound::AROUND_GROUP));
                        arounds += 1;
                        i += width;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            '$' => {
                out.push_str(if flags.multiline {
                    "(?m:$)"
                } else if native {
                    "(?mR:$)"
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
    out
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
        let rest = Native::new(&syntax_tree(rest, flags)?, flags.ascii)?;
        let groups = rest.groups;
        branches.push(Branch {
            behind,
            rest,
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
            assert_eq!(in_class(word_class(false), c), listed(code), "U+{code:04X}");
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
        assert_eq!(re.plan(), Plan::Native);
        let found = re.try_search(&ascii).unwrap().expect("found");
        assert_eq!(found.g(1), "found_it");
        assert_eq!(re.try_finditer(&ascii).unwrap().len(), 1);
        // A combining mark is a word character to the regex crate and not to Python.
        let marked = past_two_megabytes("let x\u{301} = 1; // xfn _fn\n");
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
        assert_eq!(fun.plan(), Plan::Native);
        assert_eq!(fun.search("\u{301}fn").map(|m| m.start()), Some(2));
        assert!(fun.search("\u{b2}fn").is_none());
        assert!(fun.match_("fn x").is_some());
        assert!(fun.match_("fnx").is_none());
        assert!(fun.fullmatch("fn").is_some());
        let after = Re::new(r"\w\b", NONE);
        assert_eq!(after.plan(), Plan::Native);
        assert_eq!(after.search("a\u{301}").map(|m| m.end()), Some(1));
        assert_eq!(
            after.search("a\u{b2}").map(|m| (m.start(), m.end())),
            Some((1, 3))
        );
    }

    #[test]
    fn pyre_a_dollar_and_a_leading_boundary_keep_pythons_answers() {
        let end = Re::new(r"\bfn$", NONE);
        assert_eq!(end.plan(), Plan::Native);
        assert!(end.search("a fn").is_some());
        assert_eq!(
            end.search("a fn\n").map(|m| (m.start(), m.end())),
            Some((2, 4))
        );
        assert!(end.search("a fn\nb").is_none());
        // A quantifier takes the literal's last character: `fo` is the literal of `\bfoo?`.
        let opt = Re::new(r"\bfoo?x", NONE);
        assert_eq!(opt.search("\u{301}fox").map(|m| m.whole()), Some("fox"));
        assert_eq!(opt.search("\u{301}foox").map(|m| m.whole()), Some("foox"));
        // Overlapping occurrences: the leftmost match wins, as Python's search gives it.
        let rep = Re::new(r"\baa+b", NONE);
        assert_eq!(rep.search("\u{301} aaab").map(|m| m.start()), Some(3));
        let alt = Re::new(r"\bfn|x", NONE);
        assert_eq!(alt.plan(), Plan::Native);
        assert_eq!(alt.search("\u{301}yx").map(|m| m.whole()), Some("x"));
    }

    /// Each match of `finditer` as `start-end` of every group, `-` for a group that took no
    /// part, the matches apart by a space.
    fn found(re: &Re, text: &str) -> String {
        let spans = |m: &Caps| {
            let groups = m
                .spans
                .iter()
                .map(|span| span.map_or("-".to_string(), |(start, end)| format!("{start}-{end}")));
            groups.collect::<Vec<_>>().join(",")
        };
        re.finditer(text)
            .iter()
            .map(spans)
            .collect::<Vec<_>>()
            .join(" ")
    }

    // Each expected value is CPython 3.12's finditer of the same pattern over the same text, in
    // byte offsets. U+0301 and U+203F are word characters to the regex crate and not to Python,
    // U+00B2 the reverse, U+1C89 a letter CPython 3.12 does not know.
    #[test]
    fn pyre_a_boundary_and_a_dollar_run_on_the_automata_with_pythons_answers() {
        let cases: &[(&str, Flags, &str, &str)] = &[
            (r"\bfoo\b", NONE, "foo foo foo_ _foo foo2 2foo xfoo foox", "0-3 4-7"),
            (r"\bfoo\b", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "3-6 13-16 28-31 38-41 42-45"),
            (r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+cargo\b", NONE, "WZ_A_REQUIRE=1 cargo x\u{301}WZ_REQUIRE_B=1  cargo\u{b2} WZ_REQUIRE=1 cargo\u{301} \u{b2}WZ_REQUIRE=1 cargo", "0-20,0-12 48-66,48-58"),
            (r"\b", NONE, "ab c\u{301}d \u{e9}e\n", "0-0 2-2 3-3 4-4 6-6 7-7 8-8 11-11"),
            (r"\b", NONE, "", ""),
            (r"\b", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "0-0 1-1 3-3 6-6 7-7 12-12 13-13 16-16 19-19 24-24 28-28 31-31 38-38 41-41 42-42 45-45 49-49 54-54"),
            (r"\B", NONE, "ab c\u{301}d \u{e9}e\n", "1-1 10-10 12-12"),
            (r"\B", NONE, "", ""),
            (r"\b\w+\b", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "0-1 3-6 7-12 13-16 19-24 28-31 38-41 42-45 49-54"),
            (r"\b\w+\b", NONE, "ab c\u{301}d \u{e9}e\n", "0-2 3-4 6-7 8-11"),
            (r"\w+\b", NONE, "ab c\u{301}d \u{e9}e\n", "0-2 3-4 6-7 8-11"),
            (r"(foo\b)", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "3-6,3-6 9-12,9-12 13-16,13-16 28-31,28-31 38-41,38-41 42-45,42-45 51-54,51-54"),
            (r"[^ ]*\bfoo\b", NONE, "foo foo foo_ _foo foo2 2foo xfoo foox", "0-3 4-7"),
            (r"[^ ]*\bfoo\b", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "0-6 13-16 25-31 35-41 42-45"),
            (r"\bcase\b.*\bin\s*$", M, "case \"$x\" in\nesac\ncase y\u{301} in  \n", "0-12 18-32"),
            (r"\bcase\b.*\bin\s*$", NONE, "case \"$x\" in\nesac\ncase y\u{301} in  \n", "18-32"),
            (r"--version\b|--help\b|\bcommand\s+-v\b", NONE, "--version --helpx command  -v \u{301}command -v", "0-9 18-29 32-42"),
            (r"(?i)0x0?[fF]\b", NONE, "x=0x0F y=0xfz z=0Xf\u{301}", "2-6 16-19"),
            (r"\bfoo", A, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "3-6 9-12 13-16 19-22 28-31 38-41 42-45 51-54"),
            (r"\bfoo", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "3-6 13-16 19-22 28-31 38-41 42-45"),
            (r"o\Bo|\Bf", NONE, "foo foo foo_ _foo foo2 2foo xfoo foox", "1-3 5-7 9-11 14-15 15-17 19-21 24-25 25-27 29-30 30-32 34-36"),
            (r".\b.", NONE, "ab c\u{301}d \u{e9}e\n", "1-3 3-6 6-8"),
            (r".\b.", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "0-3 5-7 11-13 15-18 18-20 22-25 25-29 30-34 35-39 40-42 44-48 48-51"),
            (r"$", NONE, "ab c\u{301}d \u{e9}e\n", "11-11 12-12"),
            (r"$", NONE, "", "0-0"),
            (r"\w+$", NONE, "ab c\u{301}d \u{e9}e\n", "8-11"),
            (r"(\w+)$", M, "ab c\u{301}d \u{e9}e\n", "8-11,8-11"),
            (r"x*\b", NONE, "xx x\u{301}x", "0-2 2-2 3-4 4-4 6-7 7-7"),
            (r"(?:^|[;&|]|\bif\s+!?\s*|\bthen\s+)echo", NONE, "if echo;echo then  echo xif echo", "0-7 7-12 13-23"),
            (r"\b(?:a|bc)\b", NONE, "a bc abc bca a\u{301}", "0-1 2-4 13-14"),
            (r"(\w)?\b", NONE, "ab c", "0-0,- 1-2,1-2 2-2,- 3-4,3-4 4-4,-"),
            (r"(\w)?\b", NONE, "ab c\u{301}d \u{e9}e\n", "0-0,- 1-2,1-2 2-2,- 3-4,3-4 4-4,- 6-7,6-7 7-7,- 8-8,- 10-11,10-11 11-11,-"),
            (r"(?:\w+|\s)\b", NONE, "ab c\u{301}d \u{e9}e\n", "0-2 2-3 3-4 6-7 7-8 8-11"),
            (r"\B\w*", NONE, "ab c\u{301}d \u{e9}e\n", "1-2 10-11 12-12"),
            (r"foo\b|foo", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "3-6 9-12 13-16 19-22 28-31 38-41 42-45 51-54"),
            (r"(?:(f)|(o))\b", NONE, "x\u{301}foo \u{b2}foo foo\u{301} foo\u{b2} \u{203f}foo\u{203f} \u{1c89}foo foo\u{1c89} \u{e9}foo", "5-6,-,5-6 11-12,-,11-12 15-16,-,15-16 30-31,-,30-31 40-41,-,40-41 44-45,-,44-45 53-54,-,53-54"),
        ];
        for &(pattern, flags, text, python) in cases {
            let re = Re::new(pattern, flags);
            assert_eq!(re.plan(), Plan::Native, "{pattern}");
            assert_eq!(found(&re, text), python, "{pattern} over {text:?}");
        }
        // A boundary the rewrite cannot place: the VM, whatever the text.
        assert_eq!(Re::new(r"(?:a?)*\b", NONE).plan(), Plan::Fancy);
    }

    // CPython 3.12's answers: after an empty match, finditer takes a match at the same place
    // that consumes before it moves on.
    #[test]
    fn pyre_finditer_after_an_empty_match_takes_a_longer_one_there() {
        let cases: &[(&str, Flags, &str, &str)] = &[
            (r"^|\w+", NONE, "foo bar", "0-0 0-3 4-7"),
            (r"\w*?", NONE, "ab c", "0-0 0-1 1-1 1-2 2-2 3-3 3-4 4-4"),
            (r"a??", NONE, "aa", "0-0 0-1 1-1 1-2 2-2"),
            (r"\b|\w+", NONE, "ab c", "0-0 0-2 2-2 3-3 3-4 4-4"),
            (r"x*", NONE, "axxb", "0-0 1-3 3-3 4-4"),
            (r"(?m)^", NONE, "a\nb", "0-0 2-2"),
            (
                r"(|a)b?",
                NONE,
                "aab b",
                "0-0,0-0 0-1,0-1 1-1,1-1 1-3,1-2 3-3,3-3 4-5,4-4 5-5,5-5",
            ),
            (
                r"(?:|\bx)y?",
                NONE,
                "x xy\u{301}x",
                "0-0 0-1 1-1 2-2 2-4 4-4 6-6 6-7 7-7",
            ),
            (r"$|\n", NONE, "a\n", "1-1 1-2 2-2"),
            (r"\B|b", NONE, "ab b", "1-1 1-2 3-4"),
        ];
        for &(pattern, flags, text, python) in cases {
            let re = Re::new(pattern, flags);
            assert_eq!(re.plan(), Plan::Native, "{pattern}");
            assert_eq!(found(&re, text), python, "{pattern} over {text:?}");
        }
        let branches = Re::new(r"(?<!xy)\B|b", NONE);
        assert_eq!(branches.plan(), Plan::Branches);
        assert_eq!(found(&branches, "ab xyb xb"), "1-1 1-2 4-4 5-6 8-8 8-9");
    }

    // CPython 3.12's answers.
    #[test]
    fn pyre_a_boundary_reads_the_text_before_pos_and_anchors_as_python_does() {
        let span = |m: Option<Caps>| m.map(|m| (m.start(), m.end()));
        let lead = Re::new(r"\bfoo", NONE);
        assert_eq!(span(lead.search_in("xfoo foo", 1, 8)), Some((5, 8)));
        assert_eq!(span(lead.search_in("foo foo", 4, 7)), Some((4, 7)));
        let trail = Re::new(r"foo\b", NONE);
        assert_eq!(span(trail.match_("foo bar")), Some((0, 3)));
        assert!(trail.match_("foobar").is_none());
        assert_eq!(span(trail.fullmatch("foo")), Some((0, 3)));
        // CPython 3.12's `\B` never holds on an empty text.
        let not = Re::new(r"\B", NONE);
        assert!(not.search("").is_none() && not.fullmatch("").is_none());
        assert_eq!(span(Re::new(r"\B|", NONE).search("")), Some((0, 0)));
        assert!(not.search_in("ab", 1, 1).is_none());
        assert_eq!(span(not.search_in("ab", 1, 2)), Some((1, 1)));
        let end = Re::new(r"\bfoo$", NONE);
        assert!(end.fullmatch("foo\n").is_none());
        assert_eq!(span(end.search("foo\n")), Some((0, 3)));
        assert_eq!(
            span(Re::new(r"(?:x|\Bfoo)", NONE).search("afoo foo")),
            Some((1, 4))
        );
    }

    #[test]
    fn pyre_a_boundary_past_two_megabytes_never_reaches_the_vm() {
        // A backtrack limit of 1 makes any search the VM ran an error.
        let arming = r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+cargo\b";
        let any = r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+(\S+)";
        let nested = r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+bash\s+scripts/run-ci\.sh";
        // CPython 3.12 finds one arming in each chunk, at bytes 29..47: SUPERSCRIPT TWO after
        // the first `cargo` is a word character to Python, U+0301 before the second `WZ_` is not.
        let chunk = "x\u{301} WZ_A_REQUIRE=1 cargo\u{b2} \u{301}WZ_REQUIRE=1 cargo\n";
        assert_eq!(chunk.len(), 48);
        let text = chunk.repeat(2 * 1024 * 1024 / chunk.len() + 1);
        let re = Re::with_backtrack_limit(arming, NONE, 1);
        assert_eq!(re.plan(), Plan::Native);
        let found = re.try_finditer(&text).unwrap();
        assert_eq!(found.len(), text.len() / chunk.len());
        for (i, m) in found.iter().enumerate() {
            let at = i * chunk.len();
            assert_eq!(
                (m.start(), m.end(), m.g(1)),
                (at + 29, at + 47, "WZ_REQUIRE")
            );
        }
        let any = Re::with_backtrack_limit(any, NONE, 1);
        assert_eq!(any.try_finditer(&text).unwrap().len(), 2 * found.len());
        let nested = Re::with_backtrack_limit(nested, NONE, 1);
        assert!(nested.try_search(&text).unwrap().is_none());
    }

    // Each expected value is CPython 3.12's finditer of the same pattern over the same text, in
    // byte offsets.
    #[test]
    fn pyre_a_look_around_one_character_wide_runs_on_the_automata_with_pythons_answers() {
        let cases: &[(&str, Flags, &str, &str)] = &[
            (r"(?<![A-Za-z0-9_])wz_capture(?![A-Za-z0-9_])", NONE, "wz_capture xwz_capture wz_capturex wz_capture_ (wz_capture) wz_capture\u{e9} \u{e9}wz_capture-wz_capture", "0-10 48-58 60-70 75-85 86-96"),
            (r"(?<![\w-])(nounstable-shm|unstable-shm|nounstable|unstable)(?![\w-])", NONE, "unstable no-unstable nounstable-shm x-unstable unstable-shmx unstable_ (unstable-shm)", "0-8,0-8 21-35,21-35 72-84,72-84"),
            (r#"(?<=[\w)\]`\"*])[.?!]\s+(?=[A-Z(`*\[])"#, NONE, "One. Two? x. (Three) end.  `Four`! five. Six", "3-5 11-13 24-27 39-41"),
            (r"(?<![\w$])([A-Z][A-Z0-9_]*_REQUIRE)=", NONE, "WZ_A_REQUIRE= $WZ_B_REQUIRE= xWZ_C_REQUIRE= WZ_D_REQUIRE=", "0-13,0-12 44-57,44-56"),
            (r"^([a-z][a-z0-9-]*):(?!:)(\S.*)$", M, "a:b\nab::c\nx-y:z\n", "0-3,0-1,2-3 10-15,10-13,14-15"),
            (r"(?<![\w/.-])(crates/[\w/.-]+\.rs)(?=[`:,;\s)]|$)", NONE, "see crates/a.rs: crates/b.rs, x/crates/c.rs `crates/d.rs` crates/e.rs", "4-15,4-15 17-28,17-28 45-56,45-56 58-69,58-69"),
            (r"(?<=a)b", NONE, "aab ab ba bab", "2-3 5-6 12-13"),
            (r"(?<!a)b", NONE, "aab ab ba bab", "7-8 10-11"),
            (r"b(?=a)", NONE, "aab ab ba bab", "7-8 10-11"),
            (r"b(?!a)", NONE, "aab ab ba bab", "2-3 5-6 12-13"),
            (r"x(?=[ab])\w", NONE, "xay xby xa xaz", "0-2 4-6 8-10 11-13"),
            (r"x(?![ab])\w*", NONE, "xay xby xa xaz", ""),
            (r"[ab](?<=a)\w", NONE, "aab ab ba bab", "0-2 4-6 11-13"),
            (r"\w+(?<!b)\b", NONE, "aab ab ba bab", "7-9"),
            (r"foo(?=\s|;|$)", NONE, "foo foo; foo\nfoo", "0-3 4-7 9-12 13-16"),
            (r"foo(?=\s|;|$)", NONE, "foo foo;\n", "0-3 4-7"),
            (r"foo(?!\w|\Z)", NONE, "foo foo; foo\nfoo", "0-3 4-7 9-12"),
            (r"(?=a)", NONE, "aab ab ba bab", "0-0 1-1 4-4 8-8 11-11"),
            (r"(?!a)", NONE, "aab ab ba bab", "2-2 3-3 5-5 6-6 7-7 9-9 10-10 12-12 13-13"),
            (r"(?<=a)", NONE, "aab ab ba bab", "1-1 2-2 5-5 9-9 12-12"),
            (r"(?<!a)", NONE, "aab ab ba bab", "0-0 3-3 4-4 6-6 7-7 8-8 10-10 11-11 13-13"),
            (r"(?<![a-z])x\w", I, "Xa xA _xa 1xa", "0-2 3-5 7-9 11-13"),
            (r"(?<=\w)\b", NONE, "a\u{301}b c\u{301}", "1-1 4-4 6-6"),
            (r"(?<!\w)\w", NONE, "a\u{301}b c\u{301}", "0-1 3-4 5-6"),
            (r"(?m)(?<=^)\w|\w(?=$)", NONE, "a:b\nab::c\nx-y:z\n", "0-1 2-3 4-5 8-9 10-11 14-15"),
        ];
        for &(pattern, flags, text, python) in cases {
            let re = Re::new(pattern, flags);
            assert_eq!(re.plan(), Plan::Native, "{pattern}");
            assert_eq!(found(&re, text), python, "{pattern} over {text:?}");
        }
    }

    // CPython 3.12's answers. A look-around that reads more than one character, or a `$` that
    // a newline in the body does not cover, is no condition on one character; one inside a
    // repetition whose counts end in characters it reads apart would need each count written
    // after each other.
    #[test]
    fn pyre_a_wider_look_around_stays_off_the_automata() {
        let cases: &[(&str, Plan, &str, &str)] = &[
            (r"\b\w+\b(?!\s*\.)", Plan::Fancy, "a.b c . d", "2-3 8-9"),
            (r"foo(?=;|$)", Plan::Fancy, "foo; foo\n", "0-3 5-8"),
            (r"(?<=\w\w)x", Plan::Branches, "abx ax", "2-3"),
            (
                r"(?:(?<=a)b|(?<!a)a)+",
                Plan::Fancy,
                "aab ab ba bab",
                "0-1 2-3 4-6 8-9 11-13",
            ),
        ];
        for &(pattern, plan, text, python) in cases {
            let re = Re::new(pattern, NONE);
            assert_eq!(re.plan(), plan, "{pattern}");
            assert_eq!(found(&re, text), python, "{pattern} over {text:?}");
        }
    }

    /// The least backtrack limit, at most 64, under which `finditer` of `pattern` over `text` completes.
    fn least_limit(pattern: &str, text: &str) -> usize {
        (1..=64)
            .find(|&limit| {
                Re::with_backtrack_limit(pattern, NONE, limit)
                    .try_finditer(text)
                    .is_ok()
            })
            .unwrap_or_else(|| panic!("{pattern} needs a backtrack limit above 64 over {text:?}"))
    }

    // A pattern on the VM runs anchored at each place a match of its relaxed form starts, so
    // its backtrack limit bounds the work at one place: the limit one copy of a text needs is
    // the limit four megabytes of copies need. The answers are CPython 3.12's over one copy,
    // and CPython gives the same over every copy of it and none over the barren text, whose
    // failing starts cost the VM's own search over the whole text more than that limit.
    #[test]
    fn pyre_a_look_ahead_on_the_vm_spends_its_backtrack_limit_per_start() {
        const PATTERN: &str = r"\b(?:const|static)\s+(?!mut\b)([A-Za-z_]\w*)\s*:[^=]*=\s*";
        const UNIT: &str = concat!(
            "// the const and static items of a file\n",
            "static mut COUNTER: u32 = 0;\n",
            "pub const LIMIT: usize = 8;\n",
            "static   mut SPACED: u8 = 6;\n",
            "const mut_ok: i8 = 4;\n",
            "static  mutable : &str = \"x\";\n",
            "nonconst hidden: u8 = 3;\n",
            "\u{e9}const accent: u8 = 7;\n",
            "const fn helper() -> u8 { 1 }\n",
            "pub(crate) static \u{dc}n\u{ef}code: u8 = 2;\n",
            "const SPLIT:\n    u8\n    = 9;\n",
            "static mut\n    LATER: u8 = 5;\n",
            "const TAIL: u8 = 1; // ends the unit\n",
        );
        let python = "73-94,79-84 126-145,132-138 148-173,156-163 294-320,300-305 353-370,359-363";
        let barren = "static   mut COUNTER: u32 = 0;\n";
        let limit = least_limit(PATTERN, &format!("{UNIT}{barren}"));
        let re = Re::with_backtrack_limit(PATTERN, NONE, limit);
        assert_eq!(re.plan(), Plan::Fancy);
        assert_eq!(found(&re, UNIT), python);
        let copies = 4 * 1024 * 1024 / UNIT.len() + 1;
        let shifted = |copy: usize| {
            let shift = copy * UNIT.len();
            python.split(' ').map(move |m| {
                let spans = m.split(',').map(|span| {
                    let (start, end) = span.split_once('-').expect("a span");
                    let at = |n: &str| n.parse::<usize>().expect("an offset") + shift;
                    format!("{}-{}", at(start), at(end))
                });
                spans.collect::<Vec<_>>().join(",")
            })
        };
        let want = (0..copies).flat_map(shifted).collect::<Vec<_>>().join(" ");
        let long = UNIT.repeat(copies);
        assert!(
            found(&re, &long) == want,
            "the matches over {} bytes are not one copy's, copy after copy",
            long.len()
        );
        let barren = barren.repeat(4 * 1024 * 1024 / barren.len() + 1);
        assert!(re
            .try_search(&barren)
            .expect("each start within the limit")
            .is_none());
        assert!(
            re.search.captures_from_pos(&barren, 0).is_err(),
            "the VM's own search over the barren text stays within {limit}: nothing is pinned"
        );
    }

    // A backreference is any text in the relaxed form; the VM decides the match at each start.
    // The answers are CPython 3.12's; the barren text has none in CPython.
    #[test]
    fn pyre_a_backreference_on_the_vm_is_tried_where_its_relaxed_form_starts() {
        let quotes = "a \"one\" 'two' \"three' 'four\" \"5\" \"abc 'x'";
        let cases: &[(&str, &str, &str)] = &[
            (
                r#"(["'])(\w+)\1"#,
                quotes,
                "2-7,2-3,3-6 8-13,8-9,9-12 29-32,29-30,30-31 38-41,38-39,39-40",
            ),
            (
                r#"(?P<q>["'])\w+(?P=q)"#,
                quotes,
                "2-7,2-3 8-13,8-9 29-32,29-30 38-41,38-39",
            ),
            (
                r"(\w)\1",
                "aabbc abba x11",
                "0-2,0-1 2-4,2-3 7-9,7-8 12-14,12-13",
            ),
        ];
        for &(pattern, text, python) in cases {
            let re = Re::new(pattern, NONE);
            assert_eq!(re.plan(), Plan::Fancy, "{pattern}");
            assert!(re.starts.is_some(), "{pattern} has no relaxed form");
            assert_eq!(found(&re, text), python, "{pattern} over {text:?}");
        }
        let (pattern, barren) = (r#"(["'])(\w+)\1"#, "\"abcdef ");
        let re = Re::with_backtrack_limit(pattern, NONE, least_limit(pattern, barren));
        let barren = barren.repeat(4 * 1024 * 1024 / barren.len() + 1);
        assert!(re
            .try_search(&barren)
            .expect("each start within the limit")
            .is_none());
        assert!(re.search.captures_from_pos(&barren, 0).is_err());
    }

    #[test]
    fn pyre_a_look_around_past_two_megabytes_never_reaches_the_vm() {
        // A backtrack limit of 1 makes any search the VM ran an error.
        let pattern = r"(?<![A-Za-z0-9_])wz_capture(?![A-Za-z0-9_])";
        // CPython 3.12 finds two in each chunk, at bytes 2..12 and 37..47.
        let chunk = "x wz_capture xwz_capture wz_capture_ wz_capture\n";
        assert_eq!(chunk.len(), 48);
        let text = chunk.repeat(2 * 1024 * 1024 / chunk.len() + 1);
        let re = Re::with_backtrack_limit(pattern, NONE, 1);
        assert_eq!(re.plan(), Plan::Native);
        let found = re.try_finditer(&text).unwrap();
        assert_eq!(found.len(), 2 * (text.len() / chunk.len()));
        for (i, m) in found.iter().enumerate() {
            let at = i / 2 * chunk.len() + if i % 2 == 0 { 2 } else { 37 };
            assert_eq!((m.start(), m.end()), (at, at + 10));
        }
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
        assert_eq!(grown.plan(), Plan::Native);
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
        assert_eq!(two.plan(), Plan::Branches);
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
        assert_eq!(id_read.plan(), Plan::Native);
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
        assert_eq!(re.plan(), Plan::Native);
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
