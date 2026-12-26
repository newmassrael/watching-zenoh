// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the gates share for reading text the way their Python originals do: a match refused
//! after a word character (Python's `(?<![\w])`, which the `regex` crate has no syntax for),
//! `fnmatch` patterns, and Python's `repr` of the values a selftest failure prints.

use regex::{Captures, Regex};
use std::sync::LazyLock;

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\w\z").expect("a valid pattern"));

/// Whether `c` is a word character (`\w`).
pub fn is_word(c: char) -> bool {
    let mut buf = [0u8; 4];
    WORD.is_match(c.encode_utf8(&mut buf))
}

/// Every match of `re` in `text`, in order, as Python's `finditer` finds them when the pattern
/// starts with a negative lookbehind for a character `refused` accepts: a match whose text
/// `guarded` accepts and that follows such a character is no match there, and the search goes
/// on from the next character, as a lookbehind failing at that start would.
pub fn captures_not_after<'t>(
    re: &Regex,
    text: &'t str,
    guarded: impl Fn(&str) -> bool,
    refused: impl Fn(char) -> bool,
) -> Vec<Captures<'t>> {
    let mut found = Vec::new();
    let mut pos = 0;
    while pos <= text.len() {
        let Some(caps) = re.captures_at(text, pos) else {
            break;
        };
        let whole = caps.get(0).expect("group 0 is the match");
        let after = text[..whole.start()].chars().next_back();
        if guarded(whole.as_str()) && after.is_some_and(&refused) {
            pos = whole.start() + next_len(&text[whole.start()..]);
            continue;
        }
        pos = if whole.end() > whole.start() {
            whole.end()
        } else {
            whole.end() + next_len(&text[whole.end()..])
        };
        found.push(caps);
    }
    found
}

/// The length of `rest`'s first character, 1 past the end.
fn next_len(rest: &str) -> usize {
    rest.chars().next().map_or(1, char::len_utf8)
}

/// Whether `name` matches the shell pattern `pattern` as Python's `fnmatch.fnmatchcase` decides:
/// `*` any run (`/` included), `?` one character, `[..]` a class (`[!..]` its complement), an
/// unclosed `[` itself.
pub fn fnmatch(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() {
            let step = match p[pi] {
                '*' => {
                    star = Some((pi + 1, ni));
                    pi += 1;
                    continue;
                }
                '?' => Some(pi + 1),
                '[' => match class(&p, pi, n[ni]) {
                    Some((end, true)) => Some(end),
                    Some((_, false)) => None,
                    None => (n[ni] == '[').then_some(pi + 1),
                },
                c => (c == n[ni]).then_some(pi + 1),
            };
            if let Some(next) = step {
                pi = next;
                ni += 1;
                continue;
            }
        }
        match star {
            Some((after, from)) => {
                pi = after;
                ni = from + 1;
                star = Some((after, from + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// The class opening at `p[open]` (`[`): the index after its `]` and whether `c` is in it;
/// None when no `]` closes it.
fn class(p: &[char], open: usize, c: char) -> Option<(usize, bool)> {
    let mut i = open + 1;
    let negated = p.get(i) == Some(&'!');
    if negated {
        i += 1;
    }
    let first = i;
    let mut matched = false;
    while i < p.len() {
        if p[i] == ']' && i > first {
            return Some((i + 1, matched != negated));
        }
        if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
            matched |= p[i] <= c && c <= p[i + 2];
            i += 3;
        } else {
            matched |= p[i] == c;
            i += 1;
        }
    }
    None
}

/// Python's `repr` of a `str`.
pub fn py_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\x7f' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `repr` of a tuple of `str`s.
pub fn py_tuple(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|s| py_str(s)).collect();
    if inner.len() == 1 {
        format!("({},)", inner[0])
    } else {
        format!("({})", inner.join(", "))
    }
}

/// Python's `repr` of a list whose items are already written as Python writes them.
pub fn py_list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

/// Python's `repr` of a list of `str`s.
pub fn py_str_list<S: AsRef<str>>(items: &[S]) -> String {
    py_list(items.iter().map(|s| py_str(s.as_ref())))
}

#[cfg(test)]
mod tests {
    use super::{captures_not_after, fnmatch, is_word, py_str, py_str_list, py_tuple};
    use regex::Regex;

    #[test]
    fn a_match_after_a_word_character_is_refused_and_the_search_goes_on() {
        let re = Regex::new(r"caps\s*::\s*(?P<name>[A-Z][A-Z0-9_]*)\b").unwrap();
        let text = "xcaps::A caps::B wz::caps::C";
        let names: Vec<_> = captures_not_after(&re, text, |_| true, is_word)
            .iter()
            .map(|c| c["name"].to_string())
            .collect();
        assert_eq!(names, ["B", "C"]);
    }

    #[test]
    fn an_unguarded_alternative_is_kept_after_a_word_character() {
        let re = Regex::new(r"S::d\(\)|<S as D>").unwrap();
        let text = "aS::d() a<S as D>";
        let found: Vec<_> = captures_not_after(&re, text, |m| !m.starts_with('<'), is_word)
            .iter()
            .map(|c| c[0].to_string())
            .collect();
        assert_eq!(found, ["<S as D>"]);
    }

    #[test]
    fn fnmatch_is_pythons() {
        assert!(fnmatch(
            "crates/a/src/policy*.rs",
            "crates/a/src/policy_generated.rs"
        ));
        assert!(fnmatch("crates/a/src/*.rs", "crates/a/src/x/y.rs"));
        assert!(!fnmatch("crates/a/src/*.rs", "crates/a/src/x.rsx"));
        assert!(fnmatch("crates/a/src/lib.rs", "crates/a/src/lib.rs"));
        assert!(!fnmatch("crates/a/src/lib.rs", "crates/a/src/lib_rs"));
        assert!(fnmatch("a?c", "abc"));
        assert!(fnmatch("a[bx]c", "axc"));
        assert!(!fnmatch("a[!bx]c", "axc"));
        assert!(fnmatch("a[b", "a[b"));
        assert!(fnmatch("*", ""));
    }

    #[test]
    fn repr_is_pythons() {
        assert_eq!(py_str("a"), "'a'");
        assert_eq!(py_str("it's"), "\"it's\"");
        assert_eq!(py_str("it's \"x\""), "'it\\'s \"x\"'");
        assert_eq!(py_str("a\\b\n"), "'a\\\\b\\n'");
        assert_eq!(py_tuple(&["a", "b"]), "('a', 'b')");
        assert_eq!(py_str_list(&["x", "y"]), "['x', 'y']");
        assert_eq!(py_str_list::<&str>(&[]), "[]");
    }
}
