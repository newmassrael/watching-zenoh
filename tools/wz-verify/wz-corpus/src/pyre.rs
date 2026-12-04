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
//! A search fails closed. An engine that cannot complete a search (fancy_regex's backtracking
//! VM past its limit) is never read as "no match": each `try_` method hands the error back,
//! naming the pattern and the file ([`reading`]), and the method without the prefix panics
//! with that message, so a gate that cannot read a file refuses instead of passing.

use std::cell::RefCell;
use std::fmt;
use std::sync::OnceLock;

use fancy_regex::Regex;

use crate::tree::{Error, Result};

/// The characters Python's `\s` matches in a str pattern, as the body of a class.
const SPACE: &str = r"\t\n\x0B\x0C\r\x1C-\x1F \x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}";
/// The characters Python's `\w` matches in a str pattern, as the body of a class.
const WORD: &str = r"\p{L}\p{N}_";
/// The same three under `re.ASCII`.
const ASCII_SPACE: &str = r"\t\n\x0B\x0C\r ";
const ASCII_WORD: &str = r"A-Za-z0-9_";
const ASCII_DIGIT: &str = r"0-9";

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

    /// The class bodies of `\w`, `\s` and `\d` under these flags.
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
            r"\p{Nd}"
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

/// Whether Python's `str.isalnum` calls a non-ASCII character alphanumeric.
pub fn unicode_alnum(c: char) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\A[\p{L}\p{N}]\z").expect("a fixed class compiles"));
    let mut buf = [0u8; 4];
    match re.is_match(c.encode_utf8(&mut buf)) {
        Ok(found) => found,
        Err(e) => panic!("pyre: the class of a letter or number cannot be matched: {e}"),
    }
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
        let (body, flags) = leading_flags(pattern, flags);
        let rust = translate(body, flags);
        let build = |p: String| {
            Regex::new(&p).unwrap_or_else(|e| {
                panic!("the pattern {pattern:?} (as {p:?}) does not compile: {e}")
            })
        };
        let search = build(rust.clone());
        let groups = search.captures_len() - 1;
        Re {
            pattern: pattern.to_string(),
            anchored: build(format!(r"\A(?:{rust})")),
            full: build(format!(r"\A(?:{rust})\z")),
            search,
            groups,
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

    fn caps<'t>(&self, re: &Regex, text: &'t str, at: usize) -> Result<Option<Caps<'t>>> {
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

    /// `re.search`; an error when the engine cannot complete it.
    pub fn try_search<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.caps(&self.search, text, 0)
    }

    /// `re.match`; an error when the engine cannot complete it.
    pub fn try_match<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.caps(&self.anchored, text, 0)
    }

    /// `re.fullmatch`; an error when the engine cannot complete it.
    pub fn try_fullmatch<'t>(&self, text: &'t str) -> Result<Option<Caps<'t>>> {
        self.caps(&self.full, text, 0)
    }

    /// `re.finditer`: an empty match moves the search one character on; an error when the
    /// engine cannot complete it.
    pub fn try_finditer<'t>(&self, text: &'t str) -> Result<Vec<Caps<'t>>> {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= text.len() {
            let Some(m) = self.caps(&self.search, text, at)? else {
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

fn translate(pattern: &str, flags: Flags) -> String {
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
                    'w' => out.push_str(&format!("[{word}]")),
                    'W' => out.push_str(&format!("[^{word}]")),
                    's' => out.push_str(&format!("[{space}]")),
                    'S' => out.push_str(&format!("[^{space}]")),
                    'd' => out.push_str(&format!("[{digit}]")),
                    'D' => out.push_str(&format!("[^{digit}]")),
                    'b' => out.push_str(&format!(
                        "(?:(?<=[{word}])(?![{word}])|(?<![{word}])(?=[{word}]))"
                    )),
                    'B' => out.push_str(&format!(
                        "(?:(?<=[{word}])(?=[{word}])|(?<![{word}])(?![{word}]))"
                    )),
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

    #[test]
    fn pyre_an_engine_limit_is_an_error_never_no_match() {
        // Overlapping alternatives the backtracking VM runs (the lookahead keeps the pattern
        // off the automaton) exhaust its backtrack limit on 40 repetitions of "ab".
        let re = Re::new(r"(a|b|ab)*(?=c)", NONE);
        let text = "ab".repeat(40);
        let refused = re.try_search(&text).unwrap_err().to_string();
        assert!(refused.contains("(a|b|ab)*(?=c)"), "{refused}");
        assert!(refused.starts_with("a text of 80 byte(s): "), "{refused}");
        let named = reading("crates/x/src/lib.rs", || re.try_finditer(&text));
        let named = named.unwrap_err().to_string();
        assert!(
            named.starts_with("crates/x/src/lib.rs: the pattern"),
            "{named}"
        );
        assert!(re.try_sub(&text, |_| String::new()).is_err());
        assert!(re.try_match(&text).is_err());
        let panicked = std::panic::catch_unwind(|| re.search(&text)).unwrap_err();
        let said = panicked
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(said.starts_with("pyre: a text of 80 byte(s): "), "{said}");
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

    #[test]
    fn pyre_match_and_fullmatch_anchor_as_python_does() {
        let r = Re::new("ab|abc", NONE);
        assert_eq!(r.match_("abcd").map(|m| m.end()), Some(2));
        assert!(r.fullmatch("abc").is_some());
        assert!(r.match_("xab").is_none());
    }
}
