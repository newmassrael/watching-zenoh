// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The Python semantics the planner's outputs depend on, written once: what `str.strip`,
//! `str.split`, `str.splitlines` and `posixpath` do, how `json.loads` reads bytes and
//! `json.dumps` writes a value, and `hashlib.sha256`'s hex digest.
//! Each differs from the nearest Rust function on some input (Unicode whitespace, the line
//! boundaries `splitlines` knows, `normpath`'s leading slashes), and a digest is a function of
//! these bytes, so none of them is approximated by the Rust one.

use std::fmt::Write as _;

use sha2::{Digest as _, Sha256};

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

/// Whether `digits` is Python's `digitpart`: ASCII digits with single underscores between them.
fn is_digitpart(digits: &str) -> bool {
    !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_')
}

/// `int(text)` of a base-10 string: blanks around it, a sign, digits with single underscores
/// between them; none when `int` refuses it or its value is past an `i64`. A decimal digit of
/// another script, which Python reads, is refused.
pub fn int(text: &str) -> Option<i64> {
    if !is_int(text) {
        return None;
    }
    let clean: String = strip(text).chars().filter(|c| *c != '_').collect();
    clean.parse().ok()
}

/// Whether `int(text)` reads `text` in base 10, whatever the size of its value.
pub fn is_int(text: &str) -> bool {
    let body = strip(text);
    is_digitpart(body.strip_prefix(['+', '-']).unwrap_or(body))
}

/// `float(text)`: blanks around it, a sign, then `inf`, `infinity` or `nan` in any case, or
/// digits with single underscores between them, a point, an exponent; none when `float` refuses
/// it. A digit of another script, which Python reads, is refused.
pub fn float(text: &str) -> Option<f64> {
    let body = strip(text);
    let unsigned = body.strip_prefix(['+', '-']).unwrap_or(body);
    let word = unsigned.to_ascii_lowercase();
    if !matches!(word.as_str(), "inf" | "infinity" | "nan") {
        let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
            Some(at) => (&unsigned[..at], Some(&unsigned[at + 1..])),
            None => (unsigned, None),
        };
        let (whole, fraction) = match mantissa.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (mantissa, None),
        };
        let parts_read = match fraction {
            None => is_digitpart(whole),
            Some(fraction) => {
                (whole.is_empty() || is_digitpart(whole))
                    && (fraction.is_empty() || is_digitpart(fraction))
                    && !(whole.is_empty() && fraction.is_empty())
            }
        };
        let exponent_read =
            exponent.is_none_or(|e| is_digitpart(e.strip_prefix(['+', '-']).unwrap_or(e)));
        if !parts_read || !exponent_read {
            return None;
        }
    }
    let clean: String = body.chars().filter(|c| *c != '_').collect();
    clean.parse().ok()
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

    /// A value read by serde_json (a receipt), as the same shape; a number that is no `i64`
    /// becomes the string of its text as the document writes it.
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

/// `textwrap.wrap(text, width)` with every other argument its default: tabs expanded to
/// columns of 8, every ASCII whitespace character made a space, the text split where
/// `TextWrapper.wordsep_re` splits it (spaces, and after the hyphen of a hyphenated word), each
/// line as long as `width` allows, a word longer than a line broken (after a hyphen in it when
/// one fits), and the spaces at the ends of the lines dropped. Lengths are counted in
/// characters, as `len` counts them. A width of 0 is the caller's error, as it is Python's.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    assert!(width > 0, "textwrap.wrap: invalid width 0 (must be > 0)");
    let mut munged = String::with_capacity(text.len());
    let mut column = 0usize;
    for c in text.chars() {
        match c {
            '\t' => {
                let pad = 8 - column % 8;
                munged.extend(std::iter::repeat_n(' ', pad));
                column += pad;
            }
            '\n' | '\r' => {
                munged.push(' ');
                column = 0;
            }
            '\x0b' | '\x0c' => {
                munged.push(' ');
                column += 1;
            }
            c => {
                munged.push(c);
                column += 1;
            }
        }
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut at = 0;
    for found in wordsep().finditer(&munged) {
        chunks.push(munged[at..found.start()].to_string());
        chunks.push(found.whole().to_string());
        at = found.end();
    }
    chunks.push(munged[at..].to_string());
    chunks.retain(|chunk| !chunk.is_empty());
    wrap_chunks(chunks, width)
}

/// `TextWrapper.wordsep_re`, its verbose layout removed.
fn wordsep() -> &'static crate::pyre::Re {
    static WORDSEP: std::sync::OnceLock<crate::pyre::Re> = std::sync::OnceLock::new();
    WORDSEP.get_or_init(|| {
        let ws = r"[\t\n\x0b\x0c\r ]";
        let nws = r"[^\t\n\x0b\x0c\r ]";
        let wp = r#"[\w!"'&.,?]"#;
        let lt = r"[^\d\W]";
        let pattern = format!(
            r"({ws}+|(?<={wp})-{{2,}}(?=\w)|{nws}+?(?:-(?:(?<={lt}{{2}}-)|(?<={lt}-{lt}-))(?={lt}-?{lt})|(?={ws}|\Z)|(?<={wp})(?=-{{2,}}\w)))"
        );
        crate::pyre::Re::new(&pattern, crate::pyre::NONE)
    })
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// `TextWrapper._wrap_chunks` with no indent and no line limit.
fn wrap_chunks(mut chunks: Vec<String>, width: usize) -> Vec<String> {
    let blank = |chunk: &str| strip(chunk).is_empty();
    let mut lines: Vec<String> = Vec::new();
    chunks.reverse();
    while !chunks.is_empty() {
        let mut line: Vec<String> = Vec::new();
        let mut len = 0usize;
        if !lines.is_empty() && chunks.last().is_some_and(|c| blank(c)) {
            chunks.pop();
        }
        while let Some(next) = chunks.last() {
            let n = chars(next);
            if len + n > width {
                break;
            }
            len += n;
            line.extend(chunks.pop());
        }
        if chunks.last().is_some_and(|next| chars(next) > width) {
            long_word(&mut chunks, &mut line, len, width);
        }
        if line.last().is_some_and(|c| blank(c)) {
            line.pop();
        }
        if !line.is_empty() {
            lines.push(line.concat());
        }
    }
    lines
}

/// `TextWrapper._handle_long_word`: as much of the next chunk as fits, broken after its last
/// hyphen that fits when non-hyphens come before it.
fn long_word(chunks: &mut [String], line: &mut Vec<String>, len: usize, width: usize) {
    let space_left = if width < 1 { 1 } else { width - len };
    let Some(chunk) = chunks.last_mut() else {
        return;
    };
    let letters: Vec<char> = chunk.chars().collect();
    let mut end = space_left;
    if letters.len() > space_left {
        let hyphen = letters[..space_left].iter().rposition(|&c| c == '-');
        if let Some(hyphen) = hyphen {
            if hyphen > 0 && letters[..hyphen].iter().any(|&c| c != '-') {
                end = hyphen + 1;
            }
        }
    }
    let end = end.min(letters.len());
    line.push(letters[..end].iter().collect());
    *chunk = letters[end..].iter().collect();
}

/// `hashlib.sha256(data).hexdigest()`.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// `json.loads(data)` of bytes. The text is decoded with the codec `json.detect_encoding`
/// names: a UTF-32, UTF-16 or UTF-8 BOM is dropped and names it, a document without one is
/// told UTF-16 or UTF-32 by its zero bytes, and UTF-8 otherwise. In the value every object keeps
/// its keys in the order the document states them, a key stated twice keeping its first place
/// and its last value, and every number keeps its digits as written (an exponent is written
/// `e+N` or `e-N`), so an integer of any size is exact.
///
/// What Python reads and this refuses, each an Err and never another value:
/// 1. `NaN`, `Infinity` and `-Infinity`, which Python reads as floats.
/// 2. A lone surrogate, as an escape or as the bytes `surrogatepass` lets through: a Rust
///    string cannot hold one.
/// 3. Arrays and objects nested deeper than 128, where Python's limit is its recursion limit.
///
/// The error's text is serde_json's, not `JSONDecodeError`'s. Two numbers are equal as
/// `serde_json` values only when their text is (`1.0` is not `1.00`), and serde_json writes a
/// number back as its text, where `json.dumps` writes a float's `repr`.
pub fn json_loads(data: &[u8]) -> Result<serde_json::Value, String> {
    let text = json_text(data)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[derive(Clone, Copy)]
enum Codec {
    Utf8,
    Utf16 { big: bool },
    Utf32 { big: bool },
}

/// The bytes decoded as `json.loads` decodes them.
fn json_text(data: &[u8]) -> Result<String, String> {
    use Codec::{Utf16, Utf32, Utf8};
    let (codec, body) = match data {
        [0, 0, 0xfe, 0xff, rest @ ..] => (Utf32 { big: true }, rest),
        [0xff, 0xfe, 0, 0, rest @ ..] => (Utf32 { big: false }, rest),
        [0xfe, 0xff, rest @ ..] => (Utf16 { big: true }, rest),
        [0xff, 0xfe, rest @ ..] => (Utf16 { big: false }, rest),
        [0xef, 0xbb, 0xbf, rest @ ..] => (Utf8, rest),
        [0, second, _, _, ..] if *second != 0 => (Utf16 { big: true }, data),
        [0, _, _, _, ..] => (Utf32 { big: true }, data),
        [_, 0, 0, 0, ..] => (Utf32 { big: false }, data),
        [_, 0, _, _, ..] => (Utf16 { big: false }, data),
        [0, _] => (Utf16 { big: true }, data),
        [_, 0] => (Utf16 { big: false }, data),
        _ => (Utf8, data),
    };
    match codec {
        Utf8 => std::str::from_utf8(body)
            .map(str::to_string)
            .map_err(|e| format!("the document is not UTF-8: {e}")),
        Utf16 { big } => {
            if body.len() % 2 != 0 {
                return Err("the UTF-16 document ends inside a code unit".into());
            }
            let units = body.chunks_exact(2).map(|pair| {
                let pair = [pair[0], pair[1]];
                if big {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            });
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .map_err(|e| format!("the UTF-16 document holds {e}"))
        }
        Utf32 { big } => {
            if body.len() % 4 != 0 {
                return Err("the UTF-32 document ends inside a code unit".into());
            }
            body.chunks_exact(4)
                .map(|quad| {
                    let quad = [quad[0], quad[1], quad[2], quad[3]];
                    let unit = if big {
                        u32::from_be_bytes(quad)
                    } else {
                        u32::from_le_bytes(quad)
                    };
                    char::from_u32(unit)
                        .ok_or_else(|| format!("the UTF-32 document holds {unit:#x}, no character"))
                })
                .collect()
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

    /// What CPython 3.12's `int()` gives for a text.
    #[derive(Clone, Copy)]
    enum Int {
        Refused,
        Read(i64),
        PastI64,
    }
    use Int::{PastI64, Read, Refused};

    /// Each text with what CPython 3.12's `int()` and `float()` (its `repr`, none: refused)
    /// give for it.
    #[test]
    fn py_int_and_float_read_what_python_reads() {
        let cases: &[(&str, Int, Option<&str>)] = &[
            (" 12 ", Read(12), Some("12.0")),
            ("1_000", Read(1000), Some("1000.0")),
            ("1__0", Refused, None),
            ("_1", Refused, None),
            ("1_", Refused, None),
            ("+7", Read(7), Some("7.0")),
            ("-0", Read(0), Some("-0.0")),
            ("", Refused, None),
            (" ", Refused, None),
            ("0x10", Refused, None),
            ("012", Read(12), Some("12.0")),
            ("1.5", Refused, Some("1.5")),
            ("abc", Refused, None),
            ("99999999999999999999", PastI64, Some("1e+20")),
            (" -2.5e3 ", Refused, Some("-2500.0")),
            ("1_0.2_5", Refused, Some("10.25")),
            ("1_.5", Refused, None),
            ("1._5", Refused, None),
            (".5", Refused, Some("0.5")),
            ("5.", Refused, Some("5.0")),
            (".", Refused, None),
            ("e5", Refused, None),
            ("1e", Refused, None),
            ("1e+_5", Refused, None),
            ("1e_5", Refused, None),
            ("INF", Refused, Some("inf")),
            ("-Infinity", Refused, Some("-inf")),
            ("nan", Refused, Some("nan")),
            ("+NaN", Refused, Some("nan")),
            ("infx", Refused, None),
            ("1E5", Refused, Some("100000.0")),
            ("0x1p3", Refused, None),
            ("1_e5", Refused, None),
            ("1e5_0", Refused, Some("1e+50")),
            ("+.5e-3", Refused, Some("0.0005")),
            ("\t7\n", Read(7), Some("7.0")),
        ];
        for (text, want_int, want_float) in cases {
            assert_eq!(
                is_int(text),
                !matches!(want_int, Refused),
                "is_int({text:?})"
            );
            let read = match *want_int {
                Read(n) => Some(n),
                Refused | PastI64 => None,
            };
            assert_eq!(int(text), read, "int({text:?})");
            let got = float(text);
            match want_float {
                None => assert_eq!(got, None, "float({text:?})"),
                Some(repr) => {
                    let want: f64 = repr.parse().unwrap();
                    let got = got.unwrap_or_else(|| panic!("float({text:?}) refused"));
                    assert!(
                        got == want && got.is_sign_negative() == want.is_sign_negative()
                            || got.is_nan() && want.is_nan(),
                        "float({text:?}) = {got}, want {repr}"
                    );
                }
            }
        }
    }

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

    #[test]
    fn py_sha256_hex_is_hashlibs() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    fn encoded(text: &str, width: usize, big: bool, bom: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let chars = if bom { "\u{feff}" } else { "" }
            .chars()
            .chain(text.chars());
        for c in chars {
            if width == 2 {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.extend(if big {
                        unit.to_be_bytes()
                    } else {
                        unit.to_le_bytes()
                    });
                }
            } else {
                let unit = c as u32;
                out.extend(if big {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                });
            }
        }
        out
    }

    #[test]
    fn py_json_loads_decodes_as_detect_encoding_names_the_codec() {
        let doc = "{\"b\": 1, \"a\": [true, null], \"b\": \"\\u00e9\u{e9}\"}";
        let want = J::Dict(vec![
            ("b".into(), J::s("\u{e9}\u{e9}")),
            ("a".into(), J::List(vec![J::Bool(true), J::Null])),
        ]);
        let with_bom = [&b"\xef\xbb\xbf"[..], doc.as_bytes()].concat();
        for data in [
            doc.as_bytes().to_vec(),
            with_bom,
            encoded(doc, 2, false, true),
            encoded(doc, 2, true, true),
            encoded(doc, 2, false, false),
            encoded(doc, 2, true, false),
            encoded(doc, 4, false, false),
            encoded(doc, 4, true, false),
            encoded(doc, 4, false, true),
            encoded(doc, 4, true, true),
        ] {
            let read = json_loads(&data).unwrap_or_else(|e| panic!("{data:?}: {e}"));
            assert_eq!(J::from_serde(&read), want, "{data:?}");
        }
        assert_eq!(json_loads(b"7\0").unwrap(), serde_json::json!(7));
        assert_eq!(json_loads(b"\x007").unwrap(), serde_json::json!(7));
    }

    #[test]
    fn py_json_loads_keeps_a_numbers_text() {
        let read = json_loads(b"[123456789012345678901234567890, 1.50, -0, 1E5, 7]").unwrap();
        assert_eq!(
            J::from_serde(&read),
            J::List(vec![
                J::s("123456789012345678901234567890"),
                J::s("1.50"),
                J::Int(0),
                J::s("1e+5"),
                J::Int(7)
            ])
        );
        assert_eq!(
            read.to_string(),
            "[123456789012345678901234567890,1.50,-0,1e+5,7]"
        );
    }

    #[test]
    fn py_json_loads_refuses_what_it_cannot_hold() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        for data in [
            &b"NaN"[..],
            b"[Infinity]",
            b"-Infinity",
            br#""\ud800""#,
            b"\"\xed\xa0\x80\"",
            b"\xef\xbb\xbf\xef\xbb\xbf1",
            b"\xff\xfe1",
            b"\xff\xfe\0\x001\0\0",
            b"1 2",
            b"",
            deep.as_bytes(),
        ] {
            assert!(json_loads(data).is_err(), "{data:?}");
        }
    }

    #[test]
    fn py_wrap_is_textwraps() {
        assert_eq!(
            wrap("Hold the tree to a rule that a long description states over more than one line of the help, so that it wraps where textwrap wraps it, hyphen-ated words and all.", 38),
            [
                "Hold the tree to a rule that a long",
                "description states over more than one",
                "line of the help, so that it wraps",
                "where textwrap wraps it, hyphen-ated",
                "words and all."
            ]
        );
        assert_eq!(
            wrap("goof-ball goof-ball", 7),
            ["goof-", "ball", "goof-", "ball"]
        );
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\tb  c", 80), ["a       b  c"]);
        assert_eq!(wrap("   ", 10), Vec::<String>::new());
        assert_eq!(wrap("x -- y", 3), ["x", "--", "y"]);
    }
}
