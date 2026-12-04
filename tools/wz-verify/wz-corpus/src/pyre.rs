// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Python's `re` on top of `fancy_regex`: a pattern is written as the Python source writes it and
//! translated, so `\w`, `\s`, `\b`, `$` and the classes mean what they mean to Python (`\s` is
//! `str.isspace`, `\w` a letter, a number or `_`, `$` without MULTILINE also before a final
//! newline). `match`, `fullmatch`, `search`, `findall`, `finditer` and `sub` keep Python's
//! anchoring and group rules.

use std::sync::OnceLock;

use fancy_regex::Regex;

/// The characters Python's `\s` matches in a str pattern, as the body of a class.
const SPACE: &str = r"\t\n\x0B\x0C\r\x1C-\x1F \x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}";
/// The characters Python's `\w` matches in a str pattern, as the body of a class.
const WORD: &str = r"\p{L}\p{N}_";

/// Python's flags a pattern is compiled with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub multiline: bool,
    pub dotall: bool,
}

pub const M: Flags = Flags {
    multiline: true,
    dotall: false,
};
pub const S: Flags = Flags {
    multiline: false,
    dotall: true,
};
pub const MS: Flags = Flags {
    multiline: true,
    dotall: true,
};
pub const NONE: Flags = Flags {
    multiline: false,
    dotall: false,
};

/// One compiled Python pattern.
#[derive(Debug)]
pub struct Re {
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
    re.is_match(c.encode_utf8(&mut buf)).unwrap_or(false)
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
            anchored: build(format!(r"\A(?:{rust})")),
            full: build(format!(r"\A(?:{rust})\z")),
            search,
            groups,
        }
    }

    fn caps<'t>(re: &Regex, text: &'t str, at: usize) -> Option<Caps<'t>> {
        let found = re.captures_from_pos(text, at).ok().flatten()?;
        let spans = (0..found.len())
            .map(|i| found.get(i).map(|m| (m.start(), m.end())))
            .collect();
        Some(Caps { spans, text })
    }

    /// `re.search`.
    pub fn search<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::caps(&self.search, text, 0)
    }

    /// `re.match`.
    pub fn match_<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::caps(&self.anchored, text, 0)
    }

    /// `re.fullmatch`.
    pub fn fullmatch<'t>(&self, text: &'t str) -> Option<Caps<'t>> {
        Re::caps(&self.full, text, 0)
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.search(text).is_some()
    }

    /// `re.finditer`: an empty match moves the search one character on.
    pub fn finditer<'t>(&self, text: &'t str) -> Vec<Caps<'t>> {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= text.len() {
            let Some(m) = Re::caps(&self.search, text, at) else {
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
        out
    }

    /// `re.findall` of a pattern with no group or one: the whole match, or the group.
    pub fn findall(&self, text: &str) -> Vec<String> {
        assert!(
            self.groups <= 1,
            "findall of a pattern with several groups returns tuples"
        );
        self.finditer(text)
            .iter()
            .map(|m| m.g(self.groups).to_string())
            .collect()
    }

    /// `re.sub` with a function.
    pub fn sub(&self, text: &str, mut repl: impl FnMut(&Caps) -> String) -> String {
        let mut out = String::new();
        let mut last = 0;
        for m in self.finditer(text) {
            out.push_str(&text[last..m.start()]);
            out.push_str(&repl(&m));
            last = m.end();
        }
        out.push_str(&text[last..]);
        out
    }

    /// `re.sub` with a fixed text.
    pub fn sub_str(&self, text: &str, with: &str) -> String {
        self.sub(text, |_| with.to_string())
    }
}

/// `re.escape` of a text placed in a pattern this module translates.
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation() && c != '_' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn leading_flags(pattern: &str, mut flags: Flags) -> (&str, Flags) {
    let mut body = pattern;
    while let Some(rest) = body.strip_prefix("(?") {
        let Some(close) = rest.find(')') else { break };
        let letters = &rest[..close];
        if letters.is_empty() || !letters.chars().all(|c| "ms".contains(c)) {
            break;
        }
        for c in letters.chars() {
            if c == 'm' {
                flags.multiline = true;
            } else {
                flags.dotall = true;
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
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let Some(&n) = chars.get(i + 1) else {
                    out.push_str(r"\\");
                    i += 1;
                    continue;
                };
                match n {
                    'w' => out.push_str(&format!("[{WORD}]")),
                    'W' => out.push_str(&format!("[^{WORD}]")),
                    's' => out.push_str(&format!("[{SPACE}]")),
                    'S' => out.push_str(&format!("[^{SPACE}]")),
                    'd' => out.push_str(r"\p{Nd}"),
                    'D' => out.push_str(r"\P{Nd}"),
                    'b' => out.push_str(&format!(
                        "(?:(?<=[{WORD}])(?![{WORD}])|(?<![{WORD}])(?=[{WORD}]))"
                    )),
                    'B' => out.push_str(&format!(
                        "(?:(?<=[{WORD}])(?=[{WORD}])|(?<![{WORD}])(?![{WORD}]))"
                    )),
                    'Z' => out.push_str(r"\z"),
                    n if n.is_ascii() => {
                        out.push('\\');
                        out.push(n);
                    }
                    n => out.push(n),
                }
                i += 2;
            }
            '[' => i = class(&chars, i, &mut out),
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
fn class(chars: &[char], mut i: usize, out: &mut String) -> usize {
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
                    'w' => out.push_str(WORD),
                    's' => out.push_str(SPACE),
                    'd' => out.push_str(r"\p{Nd}"),
                    'W' => out.push_str(&format!("[^{WORD}]")),
                    'S' => out.push_str(&format!("[^{SPACE}]")),
                    'D' => out.push_str(r"\P{Nd}"),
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
    fn pyre_match_and_fullmatch_anchor_as_python_does() {
        let r = Re::new("ab|abc", NONE);
        assert_eq!(r.match_("abcd").map(|m| m.end()), Some(2));
        assert!(r.fullmatch("abc").is_some());
        assert!(r.match_("xab").is_none());
    }
}
