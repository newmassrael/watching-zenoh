// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The Python semantics the planner's outputs depend on, written once: what `str.strip`,
//! `str.split`, `str.splitlines` and `posixpath` do, and how `json.dumps` writes a value.
//! Each differs from the nearest Rust function on some input (Unicode whitespace, the line
//! boundaries `splitlines` knows, `normpath`'s leading slashes), and a digest is a function of
//! these bytes, so none of them is approximated by the Rust one.

use std::fmt::Write as _;

/// `str.isspace` for one character.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\x0b'
            | '\x0c'
            | '\r'
            | '\x1c'..='\x1f'
            | ' '
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// `str.strip()`.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `str.lstrip()`.
pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `str.rstrip()`.
pub fn rstrip(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `str.strip(chars)`.
pub fn strip_chars<'a>(s: &'a str, chars: &str) -> &'a str {
    s.trim_matches(|c| chars.contains(c))
}

/// `str.split()`: runs of whitespace separate, none is empty.
pub fn split_ws(s: &str) -> Vec<&str> {
    s.split(is_space).filter(|w| !w.is_empty()).collect()
}

/// Whether `c` ends a line for `str.splitlines` (`\r\n` is one boundary, handled by the caller).
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// `str.splitlines()`: the lines without their ends; a final line end opens no empty line.
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut iter = s.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if is_line_break(c) {
            out.push(&s[start..i]);
            let mut next = i + c.len_utf8();
            if c == '\r' {
                if let Some(&(j, '\n')) = iter.peek() {
                    iter.next();
                    next = j + 1;
                }
            }
            start = next;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `str.isalnum()` for one character: a letter or a number of any script.
pub fn is_alnum(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric();
    }
    crate::pyre::unicode_alnum(c)
}

/// Text decoded the way `bytes.decode("utf-8", "replace")` decodes it.
pub fn decode_replace(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// What a text-mode `subprocess` read gives: universal newlines.
pub fn universal_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// `posixpath.normpath`.
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let mut initial = usize::from(path.starts_with('/'));
    if initial == 1 && path.starts_with("//") && !path.starts_with("///") {
        initial = 2;
    }
    let mut comps: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp != ".." || (initial == 0 && comps.is_empty()) || comps.last() == Some(&"..") {
            comps.push(comp);
        } else if !comps.is_empty() {
            comps.pop();
        }
    }
    let mut out = "/".repeat(initial);
    out.push_str(&comps.join("/"));
    if out.is_empty() {
        ".".to_string()
    } else {
        out
    }
}

/// `posixpath.join(a, b)`.
pub fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        return b.to_string();
    }
    if a.is_empty() || a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `posixpath.dirname`.
pub fn dirname(p: &str) -> String {
    let i = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    let head = &p[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `posixpath.basename`.
pub fn basename(p: &str) -> &str {
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// A JSON value with the shape a Python dict keeps: keys in insertion order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum J {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<J>),
    Dict(Vec<(String, J)>),
}

impl J {
    pub fn s(v: impl Into<String>) -> J {
        J::Str(v.into())
    }

    pub fn strs<I, S>(items: I) -> J
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        J::List(items.into_iter().map(|s| J::Str(s.into())).collect())
    }

    /// `d.get(key)` of a dict.
    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Dict(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    /// `d[key] = value`: a key already there keeps its place.
    pub fn set(&mut self, key: &str, value: J) {
        if let J::Dict(items) = self {
            if let Some(slot) = items.iter_mut().find(|(k, _)| k == key) {
                slot.1 = value;
            } else {
                items.push((key.to_string(), value));
            }
        }
    }

    /// A value read by serde_json (a receipt), as the same shape.
    pub fn from_serde(v: &serde_json::Value) -> J {
        match v {
            serde_json::Value::Null => J::Null,
            serde_json::Value::Bool(b) => J::Bool(*b),
            serde_json::Value::Number(n) => n
                .as_i64()
                .map(J::Int)
                .unwrap_or_else(|| J::Str(n.to_string())),
            serde_json::Value::String(s) => J::Str(s.clone()),
            serde_json::Value::Array(a) => J::List(a.iter().map(J::from_serde).collect()),
            serde_json::Value::Object(o) => J::Dict(
                o.iter()
                    .map(|(k, v)| (k.clone(), J::from_serde(v)))
                    .collect(),
            ),
        }
    }
}

/// How `json.dumps` was called.
#[derive(Clone, Copy, Debug)]
pub struct Dump {
    pub sort_keys: bool,
    pub ensure_ascii: bool,
    /// `indent`; None writes one line.
    pub indent: Option<usize>,
    /// `separators=(",", ":")` when true, the default separators else.
    pub compact: bool,
}

impl Dump {
    /// `sort_keys=True, separators=(",", ":"), ensure_ascii=False`: a key's canonical bytes.
    pub const CANON: Dump = Dump {
        sort_keys: true,
        ensure_ascii: false,
        indent: None,
        compact: true,
    };
    /// `sort_keys=True, separators=(",", ":")`.
    pub const SORTED_COMPACT: Dump = Dump {
        sort_keys: true,
        ensure_ascii: true,
        indent: None,
        compact: true,
    };
    /// `separators=(",", ":")`, keys in their order.
    pub const COMPACT: Dump = Dump {
        sort_keys: false,
        ensure_ascii: true,
        indent: None,
        compact: true,
    };
    /// `json.dumps(x)` with every default.
    pub const DEFAULT: Dump = Dump {
        sort_keys: false,
        ensure_ascii: true,
        indent: None,
        compact: false,
    };
    /// `sort_keys=True, indent=1`.
    pub const RECORD: Dump = Dump {
        sort_keys: true,
        ensure_ascii: true,
        indent: Some(1),
        compact: false,
    };
}

/// `json.dumps(value, ...)`.
pub fn dumps(value: &J, how: Dump) -> String {
    let mut out = String::new();
    write_json(&mut out, value, how, 0);
    out
}

fn write_str(out: &mut String, s: &str, ensure_ascii: bool) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if ensure_ascii && (c as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{:04x}", unit);
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn newline(out: &mut String, how: Dump, depth: usize) {
    if let Some(n) = how.indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * depth));
    }
}

fn write_json(out: &mut String, value: &J, how: Dump, depth: usize) {
    let (item_sep, key_sep) = match (how.indent, how.compact) {
        (_, true) => (",", ":"),
        (Some(_), false) => (",", ": "),
        (None, false) => (", ", ": "),
    };
    match value {
        J::Null => out.push_str("null"),
        J::Bool(true) => out.push_str("true"),
        J::Bool(false) => out.push_str("false"),
        J::Int(n) => {
            let _ = write!(out, "{n}");
        }
        J::Str(s) => write_str(out, s, how.ensure_ascii),
        J::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                newline(out, how, depth + 1);
                write_json(out, item, how, depth + 1);
            }
            newline(out, how, depth);
            out.push(']');
        }
        J::Dict(items) => {
            if items.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut order: Vec<&(String, J)> = items.iter().collect();
            if how.sort_keys {
                order.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (i, (k, v)) in order.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                newline(out, how, depth + 1);
                write_str(out, k, how.ensure_ascii);
                out.push_str(key_sep);
                write_json(out, v, how, depth + 1);
            }
            newline(out, how, depth);
            out.push('}');
        }
    }
}

/// `str(value)` of a value read from JSON, as an f-string writes it.
pub fn py_str(value: Option<&J>) -> String {
    match value {
        None | Some(J::Null) => "None".to_string(),
        Some(J::Bool(true)) => "True".to_string(),
        Some(J::Bool(false)) => "False".to_string(),
        Some(J::Int(n)) => n.to_string(),
        Some(J::Str(s)) => s.clone(),
        Some(other) => py_repr(other),
    }
}

/// `repr(value)` of a value read from JSON.
pub fn py_repr(value: &J) -> String {
    match value {
        J::Str(s) => py_repr_str(s),
        J::List(items) => format!(
            "[{}]",
            items.iter().map(py_repr).collect::<Vec<_>>().join(", ")
        ),
        J::Dict(items) => format!(
            "{{{}}}",
            items
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => py_str(Some(other)),
    }
}

/// `repr(s)` of a str: single quotes unless the text holds one and no double quote.
pub fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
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
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn esc(hex: &str) -> String {
        format!("{}u{hex}", '\\')
    }

    #[test]
    fn py_splitlines_knows_every_boundary_and_no_final_empty_line() {
        assert_eq!(
            splitlines("a\nb\r\nc\rd\x0ce\u{2028}f\n"),
            vec!["a", "b", "c", "d", "e", "f"]
        );
        assert_eq!(splitlines(""), Vec::<&str>::new());
        assert_eq!(splitlines("\n"), vec![""]);
        assert_eq!(splitlines("a\n\nb"), vec!["a", "", "b"]);
    }

    #[test]
    fn py_normpath_keeps_two_leading_slashes_and_climbs() {
        assert_eq!(normpath(""), ".");
        assert_eq!(normpath("a/./b/../c"), "a/c");
        assert_eq!(normpath("../a"), "../a");
        assert_eq!(normpath("a/../.."), "..");
        assert_eq!(normpath("//a//b"), "//a/b");
        assert_eq!(normpath("///a"), "/a");
        assert_eq!(normpath("/.."), "/");
        assert_eq!(dirname("a/b/c"), "a/b");
        assert_eq!(dirname("c"), "");
        assert_eq!(dirname("/c"), "/");
        assert_eq!(join("a", "/b"), "/b");
        assert_eq!(join("", "b"), "b");
        assert_eq!(join("a/", "b"), "a/b");
    }

    #[test]
    fn py_dumps_writes_what_json_dumps_writes() {
        let v = J::Dict(vec![
            (
                "b".into(),
                J::List(vec![J::s("x\u{e9}\"\n"), J::Int(-3), J::Null]),
            ),
            ("a".into(), J::Dict(vec![])),
        ]);
        assert_eq!(
            dumps(&v, Dump::CANON),
            "{\"a\":{},\"b\":[\"x\u{e9}\\\"\\n\",-3,null]}"
        );
        let e9 = esc("00e9");
        assert_eq!(
            dumps(&v, Dump::SORTED_COMPACT),
            format!("{{\"a\":{{}},\"b\":[\"x{e9}\\\"\\n\",-3,null]}}")
        );
        assert_eq!(
            dumps(&v, Dump::DEFAULT),
            format!("{{\"b\": [\"x{e9}\\\"\\n\", -3, null], \"a\": {{}}}}")
        );
        assert_eq!(
            dumps(&v, Dump::RECORD),
            format!("{{\n \"a\": {{}},\n \"b\": [\n  \"x{e9}\\\"\\n\",\n  -3,\n  null\n ]\n}}")
        );
        let astral = format!("\"{}{}{}\"", esc("d83d"), esc("de00"), esc("0001"));
        assert_eq!(dumps(&J::s("\u{1f600}\x01"), Dump::DEFAULT), astral);
    }

    #[test]
    fn py_strip_and_split_use_unicode_whitespace() {
        assert_eq!(strip("\u{a0} a b\x1c"), "a b");
        assert_eq!(split_ws(" a\u{3000}b  c "), vec!["a", "b", "c"]);
    }
}
