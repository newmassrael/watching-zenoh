// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `no-heap-ratchet`: what the pico C ABI on the cooperative engine allocates after a session
//! opens, held per operation family so that it can only fall, until it is zero.
//!
//! The port of `scripts/lib/no_heap_ratchet_gate.py`, whose docstring states the reading, the
//! table and the rules. `scripts/run-ci.sh` and the hook run it with `--declared` (and
//! `--selftest`); the lane that measures runs `--check`, `--fill` and `--release-form`.
//!
//! This file also holds two readers the ports of batch 8 share until a shared module holds them:
//! [`pyjson`] (Python's `json.loads` with floats, `object_pairs_hook` and its error texts, and
//! `repr`/`str`/`json.dumps` of what it reads) and [`argparse`] (Python 3.12's argparse over a
//! parser of long options).
//!
//! Deliberate differences:
//!
//! 1. `--check ... --profile PROFILE` needs `wz_config.py`'s Kconfig resolver, which is not
//!    ported: the port refuses the profile as one that did not resolve (exit 1, the Python's
//!    sentence for a resolver that raises), naming the missing resolver. Without `--profile`
//!    every mode is the Python's.
//! 2. A test or C program file that is not there: Python dies with a traceback (exit 1); the
//!    port prints `FileNotFoundError: [Errno 2] No such file or directory: '<path>'` and exits 1.
//! 3. A selftest case that fails: Python raises `AssertionError` with a traceback; the port
//!    prints `AssertionError: <message>` on stderr and exits 1.
//! 4. `-h` prints the usage only (README, case 15).
//! 5. A JSON string holding a lone surrogate escape reads as U+FFFD; Python keeps the
//!    surrogate. Neither the table nor a reading holds one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{Context, Gate, Report};

use self::argparse::{Arg, Parser};
use self::pyjson::{dumps, float_repr, loads, repr, str_of, Pj};

/// Python's `json.loads` over a `str`, as CPython 3.12's C scanner reads it: the error texts
/// (`<msg>: line L column C (char P)`, positions in characters), `NaN` and `Infinity`, ints and
/// floats kept apart, a dict keeping a key's first place and last value, and an
/// `object_pairs_hook` that may refuse an object. With `repr`, `str` and `json.dumps` (default
/// arguments) of what it reads.
pub mod pyjson {
    use std::collections::HashMap;

    use wz_corpus::py;

    /// A value `json.loads` returns.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Pj {
        Null,
        Bool(bool),
        Int(i128),
        Float(f64),
        Str(String),
        List(Vec<Pj>),
        Dict(Vec<(String, Pj)>),
    }

    impl Pj {
        pub fn s(value: impl Into<String>) -> Pj {
            Pj::Str(value.into())
        }

        /// A dict of the given items, in their order.
        pub fn dict<I, K>(items: I) -> Pj
        where
            I: IntoIterator<Item = (K, Pj)>,
            K: Into<String>,
        {
            Pj::Dict(items.into_iter().map(|(k, v)| (k.into(), v)).collect())
        }

        /// `d.get(key)` of a dict; None of anything else.
        pub fn get(&self, key: &str) -> Option<&Pj> {
            match self {
                Pj::Dict(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        pub fn as_str(&self) -> Option<&str> {
            match self {
                Pj::Str(s) => Some(s),
                _ => None,
            }
        }

        pub fn as_dict(&self) -> Option<&[(String, Pj)]> {
            match self {
                Pj::Dict(items) => Some(items),
                _ => None,
            }
        }

        pub fn as_list(&self) -> Option<&[Pj]> {
            match self {
                Pj::List(items) => Some(items),
                _ => None,
            }
        }

        pub fn is_null(&self) -> bool {
            matches!(self, Pj::Null)
        }

        /// The value of an int or a float that is not a bool
        /// (`isinstance(v, (int, float)) and not isinstance(v, bool)`).
        pub fn number(&self) -> Option<f64> {
            match self {
                Pj::Int(n) => Some(*n as f64),
                Pj::Float(f) => Some(*f),
                _ => None,
            }
        }

        /// The keys of a dict, in its order.
        pub fn keys(&self) -> Vec<&str> {
            self.as_dict()
                .map(|items| items.iter().map(|(k, _)| k.as_str()).collect())
                .unwrap_or_default()
        }
    }

    /// Python's `==` of two values: a bool, an int and a float compare by value, a dict by its
    /// items whatever their order.
    pub fn py_eq(a: &Pj, b: &Pj) -> bool {
        let number = |v: &Pj| match v {
            Pj::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            other => other.number(),
        };
        match (a, b) {
            (Pj::Null, Pj::Null) => true,
            (Pj::Str(x), Pj::Str(y)) => x == y,
            (Pj::List(x), Pj::List(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q))
            }
            (Pj::Dict(x), Pj::Dict(y)) => {
                x.len() == y.len() && x.iter().all(|(k, v)| b.get(k).is_some_and(|w| py_eq(v, w)))
            }
            _ => match (number(a), number(b)) {
                (Some(x), Some(y)) => x == y,
                _ => false,
            },
        }
    }

    /// Why `json.loads` raised: a `JSONDecodeError` (its `str`), or what the pairs hook raised.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Error {
        Decode(String),
        Hook(String),
    }

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Error::Decode(message) | Error::Hook(message) => f.write_str(message),
            }
        }
    }

    /// An `object_pairs_hook` that may refuse the pairs of an object; the object is a dict of
    /// them when it does not.
    pub type Hook<'h> = &'h dyn Fn(&[(String, Pj)]) -> Result<(), String>;

    /// `json.loads(text)`, with `object_pairs_hook` when `hook` is given.
    pub fn loads(text: &str, hook: Option<Hook>) -> Result<Pj, Error> {
        let chars: Vec<char> = text.chars().collect();
        let scanner = Scanner { s: &chars, hook };
        if chars.first() == Some(&'\u{feff}') {
            return Err(scanner.error("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
        }
        let start = scanner.skip_ws(0);
        let (value, end) = match scanner.value(start) {
            Ok(found) => found,
            Err(Fail::Stop(at)) => return Err(scanner.error("Expecting value", at)),
            Err(Fail::Raise(error)) => return Err(error),
        };
        let end = scanner.skip_ws(end);
        if end != chars.len() {
            return Err(scanner.error("Extra data", end));
        }
        Ok(value)
    }

    const UXXXX: &str = concat!("Invalid \\", "uXXXX escape");

    enum Fail {
        /// The scanner's `StopIteration(idx)`: no value starts here.
        Stop(usize),
        Raise(Error),
    }

    struct Scanner<'s, 'h> {
        s: &'s [char],
        hook: Option<Hook<'h>>,
    }

    fn is_ws(c: char) -> bool {
        matches!(c, ' ' | '\t' | '\n' | '\r')
    }

    impl Scanner<'_, '_> {
        fn at(&self, i: usize) -> Option<char> {
            self.s.get(i).copied()
        }

        fn skip_ws(&self, mut i: usize) -> usize {
            while self.at(i).is_some_and(is_ws) {
                i += 1;
            }
            i
        }

        fn error(&self, msg: &str, pos: usize) -> Error {
            let before = &self.s[..pos.min(self.s.len())];
            let lineno = before.iter().filter(|c| **c == '\n').count() + 1;
            let colno = match before.iter().rposition(|c| *c == '\n') {
                Some(newline) => pos - newline,
                None => pos + 1,
            };
            Error::Decode(format!("{msg}: line {lineno} column {colno} (char {pos})"))
        }

        fn raise(&self, msg: &str, pos: usize) -> Fail {
            Fail::Raise(self.error(msg, pos))
        }

        fn literal(&self, i: usize, word: &str) -> bool {
            word.chars()
                .enumerate()
                .all(|(k, c)| self.at(i + k) == Some(c))
        }

        fn value(&self, i: usize) -> Result<(Pj, usize), Fail> {
            let Some(c) = self.at(i) else {
                return Err(Fail::Stop(i));
            };
            match c {
                '"' => return self.string(i + 1).map(|(s, end)| (Pj::Str(s), end)),
                '{' => return self.object(i + 1),
                '[' => return self.array(i + 1),
                'n' if self.literal(i, "null") => return Ok((Pj::Null, i + 4)),
                't' if self.literal(i, "true") => return Ok((Pj::Bool(true), i + 4)),
                'f' if self.literal(i, "false") => return Ok((Pj::Bool(false), i + 5)),
                'N' if self.literal(i, "NaN") => return Ok((Pj::Float(f64::NAN), i + 3)),
                'I' if self.literal(i, "Infinity") => return Ok((Pj::Float(f64::INFINITY), i + 8)),
                '-' if self.literal(i, "-Infinity") => {
                    return Ok((Pj::Float(f64::NEG_INFINITY), i + 9))
                }
                _ => {}
            }
            self.number(i)
        }

        fn number(&self, start: usize) -> Result<(Pj, usize), Fail> {
            let digit = |i: usize| self.at(i).is_some_and(|c| c.is_ascii_digit());
            let len = self.s.len();
            let mut i = start;
            if self.at(i) == Some('-') {
                i += 1;
                if i >= len {
                    return Err(Fail::Stop(start));
                }
            }
            match self.at(i) {
                Some('1'..='9') => {
                    i += 1;
                    while digit(i) {
                        i += 1;
                    }
                }
                Some('0') => i += 1,
                _ => return Err(Fail::Stop(start)),
            }
            let mut float = false;
            if i + 1 < len && self.at(i) == Some('.') && digit(i + 1) {
                float = true;
                i += 2;
                while digit(i) {
                    i += 1;
                }
            }
            if i + 1 < len && matches!(self.at(i), Some('e' | 'E')) {
                let e_start = i;
                i += 1;
                if i + 1 < len && matches!(self.at(i), Some('-' | '+')) {
                    i += 1;
                }
                while digit(i) {
                    i += 1;
                }
                if digit(i - 1) {
                    float = true;
                } else {
                    i = e_start;
                }
            }
            let text: String = self.s[start..i].iter().collect();
            let as_float = || Pj::Float(text.parse().unwrap_or(f64::NAN));
            let value = if float {
                as_float()
            } else {
                text.parse::<i128>()
                    .map(Pj::Int)
                    .unwrap_or_else(|_| as_float())
            };
            Ok((value, i))
        }

        fn hex4(&self, at: usize) -> Option<u32> {
            let mut value = 0;
            for k in 0..4 {
                value = value * 16 + self.at(at + k)?.to_digit(16)?;
            }
            Some(value)
        }

        fn string(&self, mut end: usize) -> Result<(String, usize), Fail> {
            let begin = end - 1;
            let len = self.s.len();
            let mut out = String::new();
            loop {
                let mut next = end;
                let mut stop = None;
                while next < len {
                    let c = self.s[next];
                    if c == '"' || c == '\\' {
                        stop = Some(c);
                        break;
                    }
                    if (c as u32) <= 0x1f {
                        return Err(self.raise("Invalid control character at", next));
                    }
                    next += 1;
                }
                let Some(stop) = stop else {
                    return Err(self.raise("Unterminated string starting at", begin));
                };
                out.extend(&self.s[end..next]);
                next += 1;
                if stop == '"' {
                    end = next;
                    break;
                }
                if next == len {
                    return Err(self.raise("Unterminated string starting at", begin));
                }
                let escape = self.s[next];
                if escape != 'u' {
                    end = next + 1;
                    let c = match escape {
                        '"' => '"',
                        '\\' => '\\',
                        '/' => '/',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        _ => return Err(self.raise("Invalid \\escape", end - 2)),
                    };
                    out.push(c);
                } else {
                    next += 1;
                    end = next + 4;
                    if end >= len {
                        return Err(self.raise(UXXXX, next - 1));
                    }
                    let mut code = self.hex4(next).ok_or_else(|| self.raise(UXXXX, end - 5))?;
                    if (0xd800..=0xdbff).contains(&code)
                        && end + 6 < len
                        && self.s[end] == '\\'
                        && self.s[end + 1] == 'u'
                    {
                        let low = self
                            .hex4(end + 2)
                            .ok_or_else(|| self.raise(UXXXX, end + 1))?;
                        if (0xdc00..=0xdfff).contains(&low) {
                            code = 0x10000 + (((code - 0xd800) << 10) | (low - 0xdc00));
                            end += 6;
                        }
                    }
                    out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                }
            }
            Ok((out, end))
        }

        fn object(&self, start: usize) -> Result<(Pj, usize), Fail> {
            let mut pairs: Vec<(String, Pj)> = Vec::new();
            let mut i = self.skip_ws(start);
            if self.at(i) != Some('}') {
                loop {
                    if self.at(i) != Some('"') {
                        return Err(
                            self.raise("Expecting property name enclosed in double quotes", i)
                        );
                    }
                    let (key, next) = self.string(i + 1)?;
                    i = self.skip_ws(next);
                    if self.at(i) != Some(':') {
                        return Err(self.raise("Expecting ':' delimiter", i));
                    }
                    i = self.skip_ws(i + 1);
                    let (value, next) = self.value(i)?;
                    pairs.push((key, value));
                    i = self.skip_ws(next);
                    if self.at(i) == Some('}') {
                        break;
                    }
                    if self.at(i) != Some(',') {
                        return Err(self.raise("Expecting ',' delimiter", i));
                    }
                    i = self.skip_ws(i + 1);
                }
            }
            let end = i + 1;
            if let Some(hook) = self.hook {
                hook(&pairs).map_err(|e| Fail::Raise(Error::Hook(e)))?;
                return Ok((Pj::Dict(pairs), end));
            }
            let mut dict: Vec<(String, Pj)> = Vec::with_capacity(pairs.len());
            let mut place: HashMap<String, usize> = HashMap::new();
            for (key, value) in pairs {
                match place.get(&key) {
                    Some(&at) => dict[at].1 = value,
                    None => {
                        place.insert(key.clone(), dict.len());
                        dict.push((key, value));
                    }
                }
            }
            Ok((Pj::Dict(dict), end))
        }

        fn array(&self, start: usize) -> Result<(Pj, usize), Fail> {
            let mut values = Vec::new();
            let mut i = self.skip_ws(start);
            if self.at(i) != Some(']') {
                loop {
                    let (value, next) = self.value(i)?;
                    values.push(value);
                    i = self.skip_ws(next);
                    if self.at(i) == Some(']') {
                        break;
                    }
                    if self.at(i) != Some(',') {
                        return Err(self.raise("Expecting ',' delimiter", i));
                    }
                    i = self.skip_ws(i + 1);
                }
            }
            Ok((Pj::List(values), i + 1))
        }
    }

    /// `repr(x)` of a float: the shortest digits that read back, fixed between 1e-4 and 1e16.
    pub fn float_repr(x: f64) -> String {
        if x.is_nan() {
            return "nan".to_string();
        }
        if x.is_infinite() {
            return if x > 0.0 { "inf" } else { "-inf" }.to_string();
        }
        let sci = format!("{x:e}");
        let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        let (negative, mantissa) = match mantissa.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, mantissa),
        };
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        let point = exp + 1;
        let body = if -4 < point && point <= 16 {
            if point <= 0 {
                format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
            } else if point as usize >= digits.len() {
                format!("{digits}{}.0", "0".repeat(point as usize - digits.len()))
            } else {
                format!(
                    "{}.{}",
                    &digits[..point as usize],
                    &digits[point as usize..]
                )
            }
        } else {
            let mantissa = if digits.len() > 1 {
                format!("{}.{}", &digits[..1], &digits[1..])
            } else {
                digits.clone()
            };
            let sign = if exp < 0 { '-' } else { '+' };
            format!("{mantissa}e{sign}{:02}", exp.unsigned_abs())
        };
        if negative {
            format!("-{body}")
        } else {
            body
        }
    }

    /// `repr(value)`.
    pub fn repr(value: &Pj) -> String {
        match value {
            Pj::Null => "None".to_string(),
            Pj::Bool(true) => "True".to_string(),
            Pj::Bool(false) => "False".to_string(),
            Pj::Int(n) => n.to_string(),
            Pj::Float(f) => float_repr(*f),
            Pj::Str(s) => py::py_repr_str(s),
            Pj::List(items) => format!(
                "[{}]",
                items.iter().map(repr).collect::<Vec<_>>().join(", ")
            ),
            Pj::Dict(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|(k, v)| format!("{}: {}", py::py_repr_str(k), repr(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// `str(value)`.
    pub fn str_of(value: &Pj) -> String {
        match value {
            Pj::Str(s) => s.clone(),
            other => repr(other),
        }
    }

    fn dump_str(s: &str) -> String {
        py::dumps(&py::J::s(s), py::Dump::DEFAULT)
    }

    /// `json.dumps(value)` with every default.
    pub fn dumps(value: &Pj) -> String {
        match value {
            Pj::Null => "null".to_string(),
            Pj::Bool(b) => b.to_string(),
            Pj::Int(n) => n.to_string(),
            Pj::Float(f) if f.is_nan() => "NaN".to_string(),
            Pj::Float(f) if f.is_infinite() => {
                (if *f > 0.0 { "Infinity" } else { "-Infinity" }).to_string()
            }
            Pj::Float(f) => float_repr(*f),
            Pj::Str(s) => dump_str(s),
            Pj::List(items) => format!(
                "[{}]",
                items.iter().map(dumps).collect::<Vec<_>>().join(", ")
            ),
            Pj::Dict(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|(k, v)| format!("{}: {}", dump_str(k), dumps(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{dumps, float_repr, loads, py_eq, repr, Error, Pj};

        #[test]
        fn pyjson_reads_what_json_loads_reads() {
            let doc = loads(
                " {\"a\": [1, 2.5, -0.0, 1e2, true, null, \"x\\n\"], \"a\": 3} ",
                None,
            )
            .unwrap();
            assert_eq!(doc, Pj::dict([("a", Pj::Int(3))]));
            let list = loads("[1, 2.5, 1E2, NaN]", None).unwrap();
            assert_eq!(repr(&list), "[1, 2.5, 100.0, nan]");
            assert_eq!(dumps(&list), "[1, 2.5, 100.0, NaN]");
            assert!(py_eq(&Pj::Int(2), &Pj::Float(2.0)));
        }

        #[test]
        fn pyjson_raises_the_texts_json_raises() {
            let decode = |text: &str| match loads(text, None) {
                Err(Error::Decode(message)) => message,
                other => panic!("{other:?}"),
            };
            assert_eq!(decode(""), "Expecting value: line 1 column 1 (char 0)");
            assert_eq!(
                decode("{\"a\" 1}"),
                "Expecting ':' delimiter: line 1 column 6 (char 5)"
            );
            assert_eq!(
                decode("[1 2]"),
                "Expecting ',' delimiter: line 1 column 4 (char 3)"
            );
            assert_eq!(
                decode("{1: 2}"),
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"
            );
            assert_eq!(decode("{}\n x"), "Extra data: line 2 column 2 (char 4)");
            assert_eq!(
                decode("\"ab"),
                "Unterminated string starting at: line 1 column 1 (char 0)"
            );
            assert_eq!(
                decode("[01]"),
                "Expecting ',' delimiter: line 1 column 3 (char 2)"
            );
            let hook: super::Hook = &|pairs: &[(String, Pj)]| {
                if pairs.len() > 1 {
                    Err("two".to_string())
                } else {
                    Ok(())
                }
            };
            assert_eq!(
                loads("{\"a\": 1, \"b\": 2}", Some(hook)),
                Err(Error::Hook("two".to_string()))
            );
        }

        #[test]
        fn pyjson_writes_a_float_as_repr_does() {
            for (x, want) in [
                (2.0, "2.0"),
                (0.334, "0.334"),
                (1e16, "1e+16"),
                (1e15, "1000000000000000.0"),
                (0.0001, "0.0001"),
                (0.00001, "1e-05"),
                (-1.5e-7, "-1.5e-07"),
                (-0.0, "-0.0"),
                (123456.789, "123456.789"),
            ] {
                assert_eq!(float_repr(x), want);
            }
        }
    }
}

/// Python 3.12's argparse over a parser of long options: an option abbreviated to a unique
/// prefix, `--opt=value`, `nargs` 0 (`store_true`), 1 and `+`, `type=int`, one mutually exclusive
/// group (required or not), and the errors in the order argparse raises them. The usage text is
/// the one argparse formats for the parser, given whole.
pub mod argparse {
    use std::sync::LazyLock;

    use wz_corpus::py;
    use wz_corpus::pyre::{self, Re};

    use crate::gate::Report;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Nargs {
        Zero,
        One,
        Plus,
    }

    /// One option.
    #[derive(Clone, Copy, Debug)]
    pub struct Arg {
        pub flag: &'static str,
        pub nargs: Nargs,
        pub int: bool,
        /// In the parser's mutually exclusive group.
        pub exclusive: bool,
    }

    impl Arg {
        pub const fn flag(flag: &'static str) -> Arg {
            Arg {
                flag,
                nargs: Nargs::Zero,
                int: false,
                exclusive: false,
            }
        }

        pub const fn one(flag: &'static str) -> Arg {
            Arg {
                flag,
                nargs: Nargs::One,
                int: false,
                exclusive: false,
            }
        }

        pub const fn plus(flag: &'static str) -> Arg {
            Arg {
                flag,
                nargs: Nargs::Plus,
                int: false,
                exclusive: false,
            }
        }

        pub const fn int(flag: &'static str) -> Arg {
            Arg {
                flag,
                nargs: Nargs::One,
                int: true,
                exclusive: false,
            }
        }

        pub const fn exclusive(self) -> Arg {
            Arg {
                exclusive: true,
                ..self
            }
        }
    }

    /// A parser: its program name, the usage argparse formats for it, its options in the order
    /// they were added, and whether its exclusive group is required.
    pub struct Parser {
        pub prog: &'static str,
        pub usage: &'static str,
        pub args: &'static [Arg],
        pub required: bool,
    }

    /// What the argv gave: each option taken, with its values, in the order taken.
    #[derive(Debug, Default)]
    pub struct Parsed {
        values: Vec<(&'static str, Vec<String>)>,
    }

    impl Parsed {
        fn last(&self, flag: &str) -> Option<&Vec<String>> {
            self.values
                .iter()
                .rev()
                .find(|(f, _)| *f == flag)
                .map(|(_, v)| v)
        }

        /// Whether the option was given.
        pub fn flag(&self, flag: &str) -> bool {
            self.last(flag).is_some()
        }

        /// The value of a one-value option, the last given.
        pub fn one(&self, flag: &str) -> Option<&str> {
            self.last(flag).and_then(|v| v.first()).map(String::as_str)
        }

        /// The values of a `nargs="+"` option, the last given.
        pub fn many(&self, flag: &str) -> Option<&[String]> {
            self.last(flag).map(Vec::as_slice)
        }

        /// The value of a `type=int` option.
        pub fn int(&self, flag: &str) -> Option<i64> {
            self.one(flag).and_then(parse_int)
        }
    }

    /// `int(s)` of a decimal string: blanks around it, a sign, digits with single underscores
    /// between them.
    pub fn parse_int(s: &str) -> Option<i64> {
        let body = py::strip(s);
        let (negative, digits) = match body.as_bytes().first() {
            Some(b'-') => (true, &body[1..]),
            Some(b'+') => (false, &body[1..]),
            _ => (false, body),
        };
        if digits.is_empty()
            || digits.starts_with('_')
            || digits.ends_with('_')
            || digits.contains("__")
            || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
        {
            return None;
        }
        let clean: String = digits.chars().filter(|c| *c != '_').collect();
        let value: i64 = clean.parse().ok()?;
        Some(if negative { -value } else { value })
    }

    static NEGATIVE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^-\d+$|^-\d*\.\d+$", pyre::NONE));

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Help,
        Arg(usize),
    }

    /// An argument read as an option: the option (none for one the parser has not), whether it
    /// was a single-dash prefix with `=` or a glued tail, and its explicit value.
    #[derive(Clone, Debug)]
    struct Found {
        kind: Option<Kind>,
        string: String,
        sep: bool,
        explicit: Option<String>,
    }

    fn strings(parser: &Parser) -> Vec<(&'static str, Kind)> {
        let mut out = vec![("-h", Kind::Help), ("--help", Kind::Help)];
        out.extend(
            parser
                .args
                .iter()
                .enumerate()
                .map(|(i, arg)| (arg.flag, Kind::Arg(i))),
        );
        out
    }

    fn classify(strings: &[(&'static str, Kind)], arg: &str) -> Result<Option<Found>, String> {
        if !arg.starts_with('-') {
            return Ok(None);
        }
        let exact = |s: &str| strings.iter().find(|(o, _)| *o == s).map(|(_, k)| *k);
        if let Some(kind) = exact(arg) {
            return Ok(Some(Found {
                kind: Some(kind),
                string: arg.to_string(),
                sep: false,
                explicit: None,
            }));
        }
        if arg.chars().count() == 1 {
            return Ok(None);
        }
        if let Some((option, value)) = arg.split_once('=') {
            if let Some(kind) = exact(option) {
                return Ok(Some(Found {
                    kind: Some(kind),
                    string: option.to_string(),
                    sep: true,
                    explicit: Some(value.to_string()),
                }));
            }
        }
        let mut tuples: Vec<Found> = Vec::new();
        if arg.starts_with("--") {
            let (prefix, explicit) = match arg.split_once('=') {
                Some((prefix, value)) => (prefix, Some(value.to_string())),
                None => (arg, None),
            };
            for (option, kind) in strings {
                if option.starts_with(prefix) {
                    tuples.push(Found {
                        kind: Some(*kind),
                        string: option.to_string(),
                        sep: explicit.is_some(),
                        explicit: explicit.clone(),
                    });
                }
            }
        } else {
            let short: String = arg.chars().take(2).collect();
            let tail: String = arg.chars().skip(2).collect();
            for (option, kind) in strings {
                if *option == short {
                    tuples.push(Found {
                        kind: Some(*kind),
                        string: option.to_string(),
                        sep: false,
                        explicit: Some(tail.clone()),
                    });
                } else if option.starts_with(arg) {
                    tuples.push(Found {
                        kind: Some(*kind),
                        string: option.to_string(),
                        sep: false,
                        explicit: None,
                    });
                }
            }
        }
        if tuples.len() > 1 {
            let names: Vec<&str> = tuples.iter().map(|t| t.string.as_str()).collect();
            return Err(format!(
                "ambiguous option: {arg} could match {}",
                names.join(", ")
            ));
        }
        if let Some(one) = tuples.pop() {
            return Ok(Some(one));
        }
        if NEGATIVE.match_(arg).is_some() || arg.contains(' ') {
            return Ok(None);
        }
        Ok(Some(Found {
            kind: None,
            string: arg.to_string(),
            sep: false,
            explicit: None,
        }))
    }

    /// How many of the following arguments (their pattern: `A` an argument, `O` an option, `-`
    /// a `--`) an option of `nargs` takes; None when it cannot take what it needs.
    fn take(nargs: Nargs, rest: &[char]) -> Option<usize> {
        let dashes = |from: usize| rest[from..].iter().take_while(|c| **c == '-').count();
        let lead = dashes(0);
        match nargs {
            Nargs::Zero => Some(lead),
            Nargs::One => (rest.get(lead) == Some(&'A')).then(|| lead + 1 + dashes(lead + 1)),
            Nargs::Plus => (rest.get(lead) == Some(&'A')).then(|| {
                lead + 1
                    + rest[lead + 1..]
                        .iter()
                        .take_while(|c| matches!(c, 'A' | '-'))
                        .count()
            }),
        }
    }

    /// `parser.parse_args(argv)`: what it gave, or the report argparse ends the program with (a
    /// usage error, exit 2; `-h`, the usage on stdout, exit 0).
    pub fn parse(parser: &Parser, argv: &[String]) -> Result<Parsed, Report> {
        let error = |message: String| Report::usage_error(parser.usage, parser.prog, &message);
        let strings = strings(parser);
        let mut found: Vec<Option<Found>> = vec![None; argv.len()];
        let mut pattern: Vec<char> = Vec::with_capacity(argv.len());
        for (i, arg) in argv.iter().enumerate() {
            if arg == "--" {
                pattern.push('-');
                pattern.extend(std::iter::repeat_n('A', argv.len() - i - 1));
                break;
            }
            match classify(&strings, arg) {
                Err(message) => return Err(error(message)),
                Ok(None) => pattern.push('A'),
                Ok(Some(option)) => {
                    found[i] = Some(option);
                    pattern.push('O');
                }
            }
        }
        let mut parsed = Parsed::default();
        let mut extras: Vec<&str> = Vec::new();
        let mut seen: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < argv.len() {
            let Some(option) = found[i].clone() else {
                extras.push(&argv[i]);
                i += 1;
                continue;
            };
            let Some(kind) = option.kind else {
                extras.push(&argv[i]);
                i += 1;
                continue;
            };
            let (name, nargs) = match kind {
                Kind::Help => ("-h/--help", Nargs::Zero),
                Kind::Arg(k) => (parser.args[k].flag, parser.args[k].nargs),
            };
            let ignored = |value: &str| {
                error(format!(
                    "argument {name}: ignored explicit argument {}",
                    py::py_repr_str(value)
                ))
            };
            let (mut values, stop) = match &option.explicit {
                Some(explicit) if nargs == Nargs::Zero => {
                    let single = !option.string.starts_with("--");
                    if !(single && !explicit.is_empty()) || option.sep || explicit.starts_with('-')
                    {
                        return Err(ignored(explicit));
                    }
                    (Vec::new(), i + 1)
                }
                Some(explicit) => (vec![explicit.clone()], i + 1),
                None => {
                    let Some(count) = take(nargs, &pattern[i + 1..]) else {
                        let wanted = if nargs == Nargs::One {
                            "expected one argument"
                        } else {
                            "expected at least one argument"
                        };
                        return Err(error(format!("argument {name}: {wanted}")));
                    };
                    (argv[i + 1..i + 1 + count].to_vec(), i + 1 + count)
                }
            };
            match kind {
                Kind::Help => {
                    let mut report = Report::default();
                    report.out(parser.usage);
                    return Err(report);
                }
                Kind::Arg(k) => {
                    let arg = parser.args[k];
                    if let Some(at) = values.iter().position(|v| v == "--") {
                        values.remove(at);
                    }
                    if arg.int {
                        let value = values.first().cloned().unwrap_or_default();
                        if parse_int(&value).is_none() {
                            return Err(error(format!(
                                "argument {}: invalid int value: {}",
                                arg.flag,
                                py::py_repr_str(&value)
                            )));
                        }
                    }
                    if arg.exclusive {
                        if let Some(other) = parser
                            .args
                            .iter()
                            .enumerate()
                            .find(|(o, a)| *o != k && a.exclusive && seen.contains(o))
                        {
                            return Err(error(format!(
                                "argument {}: not allowed with argument {}",
                                arg.flag, other.1.flag
                            )));
                        }
                        if !seen.contains(&k) {
                            seen.push(k);
                        }
                    }
                    parsed.values.push((arg.flag, values));
                }
            }
            i = stop;
        }
        if parser.required && seen.is_empty() {
            let names: Vec<&str> = parser
                .args
                .iter()
                .filter(|a| a.exclusive)
                .map(|a| a.flag)
                .collect();
            return Err(error(format!(
                "one of the arguments {} is required",
                names.join(" ")
            )));
        }
        if !extras.is_empty() {
            return Err(error(format!(
                "unrecognized arguments: {}",
                extras.join(" ")
            )));
        }
        Ok(parsed)
    }

    #[cfg(test)]
    mod tests {
        use super::{parse, parse_int, Arg, Parser};

        const PARSER: Parser = Parser {
            prog: "p.py",
            usage: "usage: p.py [-h] (--selftest | --check READING [READING ...] | --form ARGS) [--table TABLE] [--n N]",
            args: &[
                Arg::flag("--selftest").exclusive(),
                Arg::plus("--check").exclusive(),
                Arg::one("--form").exclusive(),
                Arg::one("--table"),
                Arg::int("--n"),
            ],
            required: true,
        };

        fn run(argv: &[&str]) -> Result<super::Parsed, String> {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            parse(&PARSER, &argv).map_err(|r| format!("{}|{}|{}", r.code, r.stdout, r.stderr))
        }

        fn error_of(argv: &[&str]) -> String {
            let e = run(argv).unwrap_err();
            e.rsplit("error: ").next().unwrap().trim_end().to_string()
        }

        #[test]
        fn argparse_takes_what_argparse_takes() {
            let p = run(&["--ch", "a", "b", "--table=t", "--n", "-3"]).unwrap();
            assert_eq!(p.many("--check").unwrap(), ["a", "b"]);
            assert_eq!(p.one("--table"), Some("t"));
            assert_eq!(p.int("--n"), Some(-3));
            let p = run(&["--form=--no-default-features --features x"]).unwrap();
            assert_eq!(p.one("--form"), Some("--no-default-features --features x"));
            let p = run(&["--form", "--a b"]).unwrap();
            assert_eq!(p.one("--form"), Some("--a b"));
            assert!(run(&["-h", "--bogus"])
                .unwrap_err()
                .starts_with("0|usage: p.py"));
            assert_eq!(parse_int(" 1_0 "), Some(10));
            assert_eq!(parse_int("1__0"), None);
        }

        #[test]
        fn argparse_refuses_as_argparse_does() {
            assert_eq!(
                error_of(&[]),
                "one of the arguments --selftest --check --form is required"
            );
            assert_eq!(
                error_of(&["--selftest", "--form", "x"]),
                "argument --form: not allowed with argument --selftest"
            );
            assert_eq!(
                error_of(&["--check"]),
                "argument --check: expected at least one argument"
            );
            assert_eq!(
                error_of(&["--form"]),
                "argument --form: expected one argument"
            );
            assert_eq!(
                error_of(&["--selftest=1"]),
                "argument --selftest: ignored explicit argument '1'"
            );
            assert_eq!(
                error_of(&["--selftest", "x", "-y"]),
                "unrecognized arguments: x -y"
            );
            assert_eq!(
                error_of(&["--selftest", "--n", "x"]),
                "argument --n: invalid int value: 'x'"
            );
            assert_eq!(
                error_of(&["--x"]),
                "one of the arguments --selftest --check --form is required"
            );
            let usage = run(&[]).unwrap_err();
            assert!(usage.starts_with("2||usage: p.py [-h]"), "{usage}");
        }
    }
}

const TABLE: &str = "deploy/no_heap_ratchet.json";
const TEST_FILE: &str = "crates/wz-capi-pico/tests/no_heap_after_open.rs";
const PROGRAM_FILE: &str = "crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c";
static PROGRAM_FAMILY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^#define NO_HEAP_FAMILY_[A-Z_]+ "([^"]+)"\s*$"#, pyre::M));
const SCHEMA: &str = "wz-no-heap-ratchet/1";
const TABLE_KEYS: [&str; 4] = ["about", "schema", "tolerance", "families"];
const CAPABILITIES_KEY: &str = "capabilities";
static REASON_CITE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"[\w./-]+\.(?:rs|h|c|py|toml|json5?):\d+", pyre::NONE));
const ROW_KEYS: [&str; 3] = ["allocs_per_round", "locked", "debt"];
const PREFIX: &str = "no-heap:";
const NOT_BUILT: &str = "not-built";
static FAMILY_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[a-z0-9][a-z0-9-]*$", pyre::NONE));
static MEASURED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^allocs=(\d+) bytes=(\d+) rounds=(\d+) windows=(\d+) max_allocs=(\d+) grown=(\d+)$",
        pyre::NONE,
    )
});
const MEASURED_FORM: &str = "allocs=<n> bytes=<b> rounds=<r> windows=<k> max_allocs=<m> grown=<g>";
static DEBT_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r"debt-[a-z0-9][a-z0-9-]*", pyre::NONE));
const DEBT_PLACEHOLDER: &str = "debt-TBD";
const PLACES: i128 = 1000;
static DECLARED_FAMILY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*\(\s*"([^"]+)",\s*Round::\w+,\s*Part::\w+,?\s*\),?\s*$"#,
        pyre::M,
    )
});
const LAYER: &str = "C1nh";
/// The cargo feature of the form whose tables take their memory at their first row.
const ON_USE_FEATURE: &str = "tables-on-use";

const PARSER: Parser = Parser {
    prog: "no_heap_ratchet_gate.py",
    usage: "usage: no_heap_ratchet_gate.py [-h]\n                               (--selftest | --declared | --check READING [READING ...] | --fill READING [READING ...] | --release-form ARGS)\n                               [--table TABLE] [--profile PROFILE]",
    args: &[
        Arg::flag("--selftest").exclusive(),
        Arg::flag("--declared").exclusive(),
        Arg::plus("--check").exclusive(),
        Arg::plus("--fill").exclusive(),
        Arg::one("--release-form").exclusive(),
        Arg::one("--table"),
        Arg::one("--profile"),
    ],
    required: true,
};

/// One family's measured line: the least window's counts, the rounds of a window, the windows
/// counted, the most window's allocations and the blocks the run kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measure {
    allocs: i128,
    nbytes: i128,
    rounds: i128,
    windows: i128,
    max_allocs: i128,
    grown: i128,
}

impl Measure {
    fn per_round_up(&self, allocs: i128) -> f64 {
        (-((-allocs * PLACES).div_euclid(self.rounds))) as f64 / PLACES as f64
    }

    /// The least window's allocations a round, rounded up to three places.
    fn ceiling(&self) -> f64 {
        self.per_round_up(self.allocs)
    }

    fn zero_everywhere(&self) -> bool {
        self.max_allocs == 0 && self.grown == 0
    }

    fn figure(&self) -> f64 {
        if self.allocs > 0 {
            return self.ceiling();
        }
        self.per_round_up(self.max_allocs.max(self.grown))
    }

    fn shown(&self) -> String {
        format!(
            "least of {} window(s): {} allocation(s) of {} byte(s) in {} round(s), {:.3} a round; \
             most: {}, {:.3} a round; kept by the run: {}",
            self.windows,
            self.allocs,
            self.nbytes,
            self.rounds,
            self.allocs as f64 / self.rounds as f64,
            self.max_allocs,
            self.max_allocs as f64 / self.rounds as f64,
            self.grown
        )
    }
}

/// The families a reading holds: each one's measure, or None for one the build has not.
type Found = BTreeMap<String, Option<Measure>>;

#[derive(Clone, Debug)]
struct Row {
    /// An int or a float of the table, or None for a row not filled.
    ceiling: Option<Pj>,
    locked: bool,
    debt: Option<String>,
}

impl Row {
    fn ceiling_value(&self) -> Option<f64> {
        self.ceiling.as_ref().and_then(Pj::number)
    }
}

/// One family's outcome, the sentence that says why, and the row to commit in its place.
#[derive(Clone, Debug)]
struct Judged {
    family: String,
    outcome: &'static str,
    sentence: String,
    edit: Option<Pj>,
}

impl Judged {
    fn new(family: &str, outcome: &'static str, sentence: String, edit: Option<Pj>) -> Judged {
        Judged {
            family: family.to_string(),
            outcome,
            sentence,
            edit,
        }
    }
}

/// What the table says of one capability: the families that measure it, or why it has none.
#[derive(Clone, Debug)]
struct CapabilityRow {
    families: Vec<String>,
    reason: Option<String>,
}

fn parse_reading(text: &str) -> (Found, Vec<String>) {
    let mut found = Found::new();
    let mut findings = Vec::new();
    for (index, line) in py::splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        let Some(at) = line.find(PREFIX) else {
            continue;
        };
        let rest = py::strip(&line[at + PREFIX.len()..]);
        let (family, body) = rest.split_once(' ').unwrap_or((rest, ""));
        let where_ = format!(
            "reading line {number} ({})",
            py::py_repr_str(py::strip(line))
        );
        if FAMILY_NAME.match_(family).is_none() {
            findings.push(format!(
                "{where_}: names no family (lowercase letters, digits and '-')"
            ));
            continue;
        }
        let body = py::strip(body);
        let reading = if body == NOT_BUILT {
            None
        } else {
            let Some(measured) = MEASURED.match_(body) else {
                findings.push(format!(
                    "{where_}: is neither `{MEASURED_FORM}` nor `{NOT_BUILT}`"
                ));
                continue;
            };
            let n = |i: usize| measured.g(i).parse::<i128>().unwrap_or(i128::MAX);
            let m = Measure {
                allocs: n(1),
                nbytes: n(2),
                rounds: n(3),
                windows: n(4),
                max_allocs: n(5),
                grown: n(6),
            };
            if m.rounds == 0 {
                findings.push(format!("{where_}: counts no round, so it measures nothing"));
                continue;
            }
            if m.windows == 0 {
                findings.push(format!(
                    "{where_}: counts no window, so it measures nothing"
                ));
                continue;
            }
            if m.max_allocs < m.allocs {
                findings.push(format!(
                    "{where_}: its most window ({}) is below its least ({}), which no count of \
                     windows gives",
                    m.max_allocs, m.allocs
                ));
                continue;
            }
            if m.windows == 1 && m.max_allocs != m.allocs {
                findings.push(format!(
                    "{where_}: one window is both the least and the most, so max_allocs is allocs"
                ));
                continue;
            }
            Some(m)
        };
        if found.contains_key(family) {
            findings.push(format!("{where_}: family {family} is read twice"));
            continue;
        }
        found.insert(family.to_string(), reading);
    }
    if found.is_empty() && findings.is_empty() {
        findings.push(format!(
            "the reading holds no `{PREFIX}` line: the measurement did not run, or printed \
             nothing this gate reads"
        ));
    }
    (found, findings)
}

fn row_pj(ceiling: Pj, locked: bool, debt: Option<&str>) -> Pj {
    Pj::dict([
        ("allocs_per_round", ceiling),
        ("locked", Pj::Bool(locked)),
        ("debt", debt.map_or(Pj::Null, Pj::s)),
    ])
}

fn locked_row() -> Pj {
    row_pj(Pj::Int(0), true, None)
}

fn format_row(family: &str, row: &Pj) -> String {
    format!("{}: {}", dumps(&Pj::s(family)), dumps(row))
}

fn row_json(row: &Row) -> Pj {
    row_pj(
        row.ceiling.clone().unwrap_or(Pj::Null),
        row.locked,
        row.debt.as_deref(),
    )
}

fn is_zero(value: &Pj) -> bool {
    value.number() == Some(0.0)
}

fn parse_row(family: &str, row: &Pj) -> (Option<Row>, Vec<String>) {
    let mut wanted: Vec<&str> = ROW_KEYS.to_vec();
    wanted.sort_unstable();
    let keys_ok = row.as_dict().is_some_and(|_| {
        let mut keys = row.keys();
        keys.sort_unstable();
        keys.dedup();
        keys == wanted
    });
    if !keys_ok {
        return (
            None,
            vec![format!(
                "{family}: a row has exactly the keys {}",
                wanted.join(", ")
            )],
        );
    }
    let (Some(ceiling), Some(locked), Some(debt)) = (
        row.get("allocs_per_round"),
        row.get("locked"),
        row.get("debt"),
    ) else {
        return (None, Vec::new());
    };
    let mut out = Vec::new();
    if !ceiling.is_null() && ceiling.number().is_none_or(|n| n < 0.0) {
        out.push(format!(
            "{family}: allocs_per_round is null or a number of at least 0, not {}",
            repr(ceiling)
        ));
    } else if let Some(n) = ceiling.number() {
        let scaled = n * PLACES as f64;
        if (scaled - scaled.round_ties_even()).abs() > 1e-6 {
            out.push(format!(
                "{family}: allocs_per_round {} has more than three decimal places, which no row \
                 --fill writes has",
                str_of(ceiling)
            ));
        }
    }
    if !matches!(locked, Pj::Bool(_)) {
        out.push(format!(
            "{family}: locked is true or false, not {}",
            repr(locked)
        ));
    }
    let debt_ok = debt.is_null()
        || debt
            .as_str()
            .is_some_and(|d| DEBT_ID.fullmatch(d).is_some() || d == DEBT_PLACEHOLDER);
    if !debt_ok {
        out.push(format!(
            "{family}: debt is null, `debt-<id>` or {DEBT_PLACEHOLDER}, not {}",
            repr(debt)
        ));
    }
    if !out.is_empty() {
        return (None, out);
    }
    let locked = matches!(locked, Pj::Bool(true));
    if locked {
        if !is_zero(ceiling) {
            out.push(format!(
                "{family}: a locked row holds 0 allocations a round, not {}",
                str_of(ceiling)
            ));
        }
        if !debt.is_null() {
            out.push(format!(
                "{family}: a locked row owes nothing, so its debt is null, not {}",
                str_of(debt)
            ));
        }
    } else if is_zero(ceiling) {
        out.push(format!(
            "{family}: a row at 0 is locked: write {}",
            format_row(family, &locked_row())
        ));
    } else if debt.is_null() {
        out.push(format!(
            "{family}: a row above 0 or not measured yet names the debt it is registered under \
             (`debt-<id>`, or {DEBT_PLACEHOLDER} until it is)"
        ));
    }
    if !out.is_empty() {
        return (None, out);
    }
    let row = Row {
        ceiling: (!ceiling.is_null()).then(|| ceiling.clone()),
        locked,
        debt: debt.as_str().map(str::to_string),
    };
    (Some(row), out)
}

/// The tolerance and the rows of a table document, or every finding that refuses it.
fn parse_table(doc: &Pj) -> Result<(f64, Vec<(String, Row)>), String> {
    let keys: BTreeSet<&str> = doc.keys().into_iter().collect();
    let allowed: BTreeSet<&str> = TABLE_KEYS
        .iter()
        .copied()
        .chain([CAPABILITIES_KEY])
        .collect();
    if doc.as_dict().is_none()
        || !TABLE_KEYS.iter().all(|k| keys.contains(k))
        || !keys.is_subset(&allowed)
    {
        let mut sorted = TABLE_KEYS.to_vec();
        sorted.sort_unstable();
        return Err(format!(
            "the table is an object with exactly the keys {}, and {CAPABILITIES_KEY} besides \
             them or not",
            sorted.join(", ")
        ));
    }
    let mut findings = Vec::new();
    if doc.get("schema") != Some(&Pj::s(SCHEMA)) {
        findings.push(format!("the schema is not {SCHEMA}"));
    }
    let tolerance = doc.get("tolerance").and_then(Pj::number);
    if !tolerance.is_some_and(|t| (0.0..1.0).contains(&t)) {
        findings.push("`tolerance` is a number from 0 up to, not including, 1".to_string());
    }
    let mut rows = Vec::new();
    match doc.get("families").and_then(Pj::as_dict) {
        Some(raw) if !raw.is_empty() => {
            for (family, body) in raw {
                if FAMILY_NAME.match_(family).is_none() {
                    findings.push(format!(
                        "{}: a family name is lowercase letters, digits and '-'",
                        py::py_repr_str(family)
                    ));
                    continue;
                }
                let (row, found) = parse_row(family, body);
                findings.extend(found);
                if let Some(row) = row {
                    rows.push((family.clone(), row));
                }
            }
        }
        _ => findings
            .push("`families` holds no family, and a table of none holds nothing".to_string()),
    }
    if !findings.is_empty() {
        return Err(findings.join("; "));
    }
    Ok((tolerance.unwrap_or(0.0), rows))
}

fn parse_capabilities(doc: &Pj) -> Result<Vec<(String, CapabilityRow)>, String> {
    let empty = Pj::Dict(Vec::new());
    let Some(raw) = doc.get(CAPABILITIES_KEY).unwrap_or(&empty).as_dict() else {
        return Err(format!(
            "`{CAPABILITIES_KEY}` is an object of one row per capability"
        ));
    };
    let mut out = Vec::new();
    let mut findings = Vec::new();
    for (cap, body) in raw {
        let keys = body.keys();
        if body.as_dict().is_none() || !(keys == ["families"] || keys == ["reason"]) {
            findings.push(format!(
                "capability {cap}: a row is {{\"families\": [...]}} or {{\"reason\": \"...\"}}"
            ));
            continue;
        }
        if let Some(families) = body.get("families") {
            let names: Option<Vec<String>> = families.as_list().and_then(|list| {
                list.iter()
                    .map(|f| {
                        f.as_str()
                            .filter(|f| FAMILY_NAME.match_(f).is_some())
                            .map(str::to_string)
                    })
                    .collect()
            });
            match names {
                Some(names) if !names.is_empty() => out.push((
                    cap.clone(),
                    CapabilityRow {
                        families: names,
                        reason: None,
                    },
                )),
                _ => findings.push(format!(
                    "capability {cap}: `families` is a list of one family name or more"
                )),
            }
        } else {
            match body.get("reason").and_then(Pj::as_str) {
                Some(reason) if REASON_CITE.search(reason).is_some() => out.push((
                    cap.clone(),
                    CapabilityRow {
                        families: Vec::new(),
                        reason: Some(reason.to_string()),
                    },
                )),
                _ => findings.push(format!(
                    "capability {cap}: a reason names the code it is read from, as <file>:<line>"
                )),
            }
        }
    }
    if !findings.is_empty() {
        return Err(findings.join("; "));
    }
    Ok(out)
}

/// `json.loads(text, object_pairs_hook=refuse_duplicates)`, its errors as `Refused` says them.
fn load_doc(text: &str) -> Result<Pj, String> {
    let refuse: pyjson::Hook = &|pairs: &[(String, Pj)]| {
        let mut seen = BTreeSet::new();
        for (key, _) in pairs {
            if !seen.insert(key.as_str()) {
                return Err(format!("the key {key} is written twice"));
            }
        }
        Ok(())
    };
    loads(text, Some(refuse)).map_err(|e| match e {
        pyjson::Error::Decode(message) => format!("not JSON: {message}"),
        pyjson::Error::Hook(message) => message,
    })
}

fn load_table(text: &str) -> Result<(f64, Vec<(String, Row)>), String> {
    parse_table(&load_doc(text)?)
}

fn load_capabilities(text: &str) -> Result<Vec<(String, CapabilityRow)>, String> {
    let doc = load_doc(text)?;
    if doc.as_dict().is_none() {
        return Err("the table is not an object".to_string());
    }
    parse_capabilities(&doc)
}

fn lookup<'a, T>(rows: &'a [(String, T)], key: &str) -> Option<&'a T> {
    rows.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn coverage(
    capabilities: &BTreeSet<String>,
    rows: &[(String, CapabilityRow)],
    found: &Found,
) -> Vec<Judged> {
    let mut out = Vec::new();
    for cap in capabilities {
        let name = format!("capability {cap}");
        match lookup(rows, cap) {
            None => out.push(Judged::new(
                &name,
                "NOT-MEASURED",
                "the profile has it, and neither a family measures it nor a reason row says it \
                 has no path after open"
                    .to_string(),
                None,
            )),
            Some(CapabilityRow {
                reason: Some(reason),
                ..
            }) => out.push(Judged::new(
                &name,
                "PASS",
                format!("no path after open: {reason}"),
                None,
            )),
            Some(row) => {
                let missing: Vec<&str> = row
                    .families
                    .iter()
                    .filter(|f| !matches!(found.get(f.as_str()), Some(Some(_))))
                    .map(String::as_str)
                    .collect();
                if missing.is_empty() {
                    out.push(Judged::new(
                        &name,
                        "PASS",
                        format!("measured by {}", row.families.join(", ")),
                        None,
                    ));
                } else {
                    out.push(Judged::new(
                        &name,
                        "NOT-MEASURED",
                        format!(
                            "its families {} were not read, or not built",
                            missing.join(", ")
                        ),
                        None,
                    ));
                }
            }
        }
    }
    out
}

fn release_form_findings(cargo_args: &str) -> Vec<String> {
    let words = py::split_ws(cargo_args);
    let mut features: Vec<&str> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if *word == "--features" && at + 1 < words.len() {
            features.extend(words[at + 1].split(','));
        } else if let Some(list) = word.strip_prefix("--features=") {
            features.extend(list.split(','));
        }
    }
    let Some(named) = features
        .iter()
        .find(|f| f.rsplit('/').next() == Some(ON_USE_FEATURE))
    else {
        return Vec::new();
    };
    vec![format!(
        "the release form resolved to on-use: its cargo arguments name `{named}`, whose tables \
         take their memory after the open; the profile states CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y \
         over its base"
    )]
}

fn fill_row(m: &Measure, row: Option<&Row>) -> Pj {
    if m.zero_everywhere() {
        return locked_row();
    }
    let debt = row
        .and_then(|r| r.debt.as_deref())
        .unwrap_or(DEBT_PLACEHOLDER);
    row_pj(Pj::Float(m.figure()), false, Some(debt))
}

fn judge(found: &Found, rows: &[(String, Row)], tolerance: f64) -> Vec<Judged> {
    let families: BTreeSet<&str> = found
        .keys()
        .map(String::as_str)
        .chain(rows.iter().map(|(f, _)| f.as_str()))
        .collect();
    let mut out = Vec::new();
    for family in families {
        let (reading, row) = (found.get(family), lookup(rows, family));
        let Some(row) = row else {
            let edit = reading.and_then(|r| r.as_ref()).map(|m| fill_row(m, None));
            out.push(Judged::new(
                family,
                "FAIL",
                "the reading has this family and the table has no row for it: a row is added \
                 with the family, never left out"
                    .to_string(),
                edit,
            ));
            continue;
        };
        let Some(reading) = reading else {
            out.push(Judged::new(
                family,
                "FAIL",
                "the table holds this family and the reading has no line for it: the \
                 measurement stopped counting it, or stopped before it"
                    .to_string(),
                None,
            ));
            continue;
        };
        let Some(m) = reading else {
            out.push(Judged::new(
                family,
                "NOT-MEASURED",
                "the build that was measured has not this family's capability (not-built), so \
                 its row is not judged"
                    .to_string(),
                None,
            ));
            continue;
        };
        let shown = m.shown();
        let Some(ceiling) = row.ceiling_value() else {
            out.push(Judged::new(
                family,
                "NOT-MEASURED",
                format!(
                    "{shown}; the row is not filled, so nothing holds the family yet: commit the \
                     row below"
                ),
                Some(fill_row(m, Some(row))),
            ));
            continue;
        };
        let ceiling_text = row.ceiling.as_ref().map(str_of).unwrap_or_default();
        if row.locked {
            if m.zero_everywhere() {
                out.push(Judged::new(
                    family,
                    "PASS",
                    format!("{shown}; locked at 0"),
                    None,
                ));
            } else if m.max_allocs == 0 {
                out.push(Judged::new(
                    family,
                    "FAIL",
                    format!(
                        "{shown}; the family is locked at 0 and its run kept {} block(s) it took \
                         after open, outside the counted rounds: capacity a warm-up grows once is \
                         the regression",
                        m.grown
                    ),
                    None,
                ));
            } else {
                out.push(Judged::new(
                    family,
                    "FAIL",
                    format!(
                        "{shown}; the family is locked at 0 allocations a round and a window \
                         allocated, so what allocates after open is the regression"
                    ),
                    None,
                ));
            }
            continue;
        }
        let per_round = m.allocs as f64 / m.rounds as f64;
        if per_round > ceiling * (1.0 + tolerance) {
            out.push(Judged::new(
                family,
                "FAIL",
                format!(
                    "{shown}; its least window is above the row's {ceiling_text} a round by more \
                     than the tolerance {}: allocations after open may only fall",
                    float_repr(tolerance)
                ),
                None,
            ));
            continue;
        }
        let debt_named = row
            .debt
            .as_deref()
            .is_some_and(|d| DEBT_ID.fullmatch(d).is_some());
        if !debt_named {
            let named = row
                .debt
                .as_deref()
                .map_or_else(|| "None".to_string(), py::py_repr_str);
            out.push(Judged::new(
                family,
                "FAIL",
                format!(
                    "{shown}; a family that still allocates is an open debt, and its row names \
                     {named}: register it in the store's inventory and write its `debt-<id>`"
                ),
                None,
            ));
            continue;
        }
        if m.zero_everywhere() {
            out.push(Judged::new(
                family,
                "PASS",
                format!(
                    "{shown}; it reached 0 in every window, so lock the row and close {}",
                    row.debt.as_deref().unwrap_or_default()
                ),
                Some(locked_row()),
            ));
            continue;
        }
        let not_yet = if m.allocs > 0 {
            ""
        } else if m.max_allocs == 0 {
            "; every window reads 0 but its run kept a block it took, and a family is locked \
             only when its run keeps none"
        } else {
            "; its least window reads 0 but another does not, and a family is locked only when \
             every window reads 0"
        };
        if m.figure() < ceiling {
            out.push(Judged::new(
                family,
                "PASS",
                format!("{shown}; under the row's {ceiling_text}, so tighten it{not_yet}"),
                Some(fill_row(m, Some(row))),
            ));
        } else {
            out.push(Judged::new(
                family,
                "PASS",
                format!("{shown}; within the row's {ceiling_text}{not_yet}"),
                None,
            ));
        }
    }
    out
}

fn exit_status(judged: &[Judged], findings: &[String]) -> u8 {
    if !findings.is_empty() || judged.iter().any(|j| j.outcome == "FAIL") {
        return 1;
    }
    if judged.iter().any(|j| j.outcome == "NOT-MEASURED") {
        3
    } else {
        0
    }
}

/// Judge a reading against a table, every family's outcome printed, with the status.
fn check_text(reading: &str, table: &str, capabilities: Option<&BTreeSet<String>>) -> Report {
    let mut report = Report::default();
    let loaded = load_table(table).and_then(|t| load_capabilities(table).map(|c| (t, c)));
    let ((tolerance, rows), cap_rows) = match loaded {
        Ok(loaded) => loaded,
        Err(why) => {
            report.err(format!(
                "  no-heap-ratchet FAIL: the table is refused: {why}"
            ));
            report.code = 1;
            return report;
        }
    };
    let (found, findings) = parse_reading(reading);
    for finding in &findings {
        report.err(format!("  no-heap-ratchet FAIL: {finding}"));
    }
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    let mut judged = judge(&found, &rows, tolerance);
    if let Some(capabilities) = capabilities {
        judged.extend(coverage(capabilities, &cap_rows, &found));
    }
    for j in &judged {
        let line = format!(
            "  no-heap-ratchet {} {}: {}",
            j.outcome, j.family, j.sentence
        );
        let edit = j.edit.as_ref().map(|edit| {
            format!(
                "  no-heap-ratchet ROW (commit it): {}",
                format_row(&j.family, edit)
            )
        });
        if j.outcome == "FAIL" {
            report.err(line);
            if let Some(edit) = edit {
                report.err(edit);
            }
        } else {
            report.out(line);
            if let Some(edit) = edit {
                report.out(edit);
            }
        }
    }
    let status = exit_status(&judged, &findings);
    let count = |o: &str| judged.iter().filter(|j| j.outcome == o).count();
    let verdict = match status {
        0 => "PASS",
        1 => "FAIL",
        _ => "NOT-MEASURED",
    };
    report.out(format!(
        "  no-heap-ratchet: {verdict}, {} family(ies): {} held, {} failed, {} not measured \
         (Layer {LAYER})",
        judged.len(),
        count("PASS"),
        count("FAIL"),
        count("NOT-MEASURED")
    ));
    report.code = status;
    report
}

/// The `families` object a reading writes over a table, and what kept it from being written.
fn fill(reading: &str, table: &str) -> (Option<Vec<(String, Pj)>>, Vec<String>) {
    let rows = match load_table(table) {
        Ok((_, rows)) => rows,
        Err(why) => return (None, vec![format!("the table is refused: {why}")]),
    };
    let (found, findings) = parse_reading(reading);
    if !findings.is_empty() {
        return (None, findings);
    }
    let families: BTreeSet<&str> = rows
        .iter()
        .map(|(f, _)| f.as_str())
        .chain(found.keys().map(String::as_str))
        .collect();
    let mut notes = Vec::new();
    let mut out = Vec::new();
    for family in families {
        let row = lookup(&rows, family);
        let measure = found.get(family).and_then(|r| r.as_ref());
        let Some(m) = measure else {
            let written = match row {
                Some(row) => row_json(row),
                None => row_pj(Pj::Null, false, Some(DEBT_PLACEHOLDER)),
            };
            out.push((family.to_string(), written));
            continue;
        };
        let mut written = fill_row(m, row);
        if let Some(row) = row {
            let above = match (
                written.get("allocs_per_round").and_then(Pj::number),
                row.ceiling_value(),
            ) {
                (Some(w), Some(c)) => w > c,
                _ => false,
            };
            if above {
                notes.push(format!(
                    "{family}: the reading ({}) is above its row, which is kept: a fill never \
                     loosens a row",
                    m.shown()
                ));
                written = row_json(row);
            }
        }
        out.push((family.to_string(), written));
    }
    (Some(out), notes)
}

fn declared_families(text: &str) -> Vec<String> {
    DECLARED_FAMILY.findall(text)
}

fn program_families(text: &str) -> Vec<String> {
    PROGRAM_FAMILY.findall(text)
}

/// What keeps the table from holding exactly the families the test and the program declare.
fn declared(table: &str, test_text: &str, program_text: Option<&str>) -> Vec<String> {
    let rows = match load_table(table) {
        Ok((_, rows)) => rows,
        Err(why) => return vec![format!("the table is refused: {why}")],
    };
    let mut families = declared_families(test_text);
    if families.is_empty() {
        return vec![format!(
            "{TEST_FILE} declares no family this gate can read (`('<name>', Round, Part)` in \
             `FAMILIES`): the reader stopped matching, which a green would hide"
        )];
    }
    if let Some(program_text) = program_text {
        let from_program = program_families(program_text);
        if from_program.is_empty() {
            return vec![format!(
                "{PROGRAM_FILE} declares no family this gate can read (`#define \
                 NO_HEAP_FAMILY_<ROLE> \"<name>\"`): the reader stopped matching, which a green \
                 would hide"
            )];
        }
        families.extend(from_program);
    }
    let unique: BTreeSet<&str> = families.iter().map(String::as_str).collect();
    let in_rows: BTreeSet<&str> = rows.iter().map(|(f, _)| f.as_str()).collect();
    let mut out: Vec<String> = unique
        .iter()
        .filter(|f| families.iter().filter(|g| g == *f).count() > 1)
        .map(|f| format!("family {f} is declared twice in {TEST_FILE}"))
        .collect();
    out.extend(unique.difference(&in_rows).map(|f| {
        format!("family {f} is measured by {TEST_FILE} and has no row in the table: a row is added with the family")
    }));
    out.extend(in_rows.difference(&unique).map(|f| {
        format!("family {f} has a row and neither {TEST_FILE} nor {PROGRAM_FILE} measures such a family")
    }));
    out
}

/// `str(Path(p))`: repeated slashes one, `.` components and a trailing slash gone.
pub(crate) fn path_str(p: &str) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let absolute = p.starts_with('/');
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

/// The text of an `OSError` an open of `path` raised.
pub(crate) fn os_error(error: &std::io::Error, path: &str) -> String {
    let text = error.to_string();
    let text = text
        .rsplit_once(" (os error ")
        .map_or(text.as_str(), |(head, _)| head)
        .to_string();
    match error.raw_os_error() {
        Some(errno) => format!("[Errno {errno}] {text}: {}", py::py_repr_str(path)),
        None => text,
    }
}

fn read_disk(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| os_error(&e, &path_str(path)))
}

fn selftest_report() -> Report {
    let mut report = Report::default();
    let mut cases = 0;
    for (_, case) in CASES {
        match case() {
            Ok(n) => cases += n,
            Err(message) => {
                report.err(format!("AssertionError: {message}"));
                report.code = 1;
                return report;
            }
        }
    }
    report.out(format!("no_heap_ratchet_gate selftest: {cases} cases pass"));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &NoHeapRatchet;

/// The gate.
pub struct NoHeapRatchet;

impl Gate for NoHeapRatchet {
    fn python(&self) -> &'static str {
        "scripts/lib/no_heap_ratchet_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--declared"]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &["--declared".to_string()])
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest_report()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match argparse::parse(&PARSER, argv) {
            Ok(args) => args,
            Err(report) => return report,
        };
        if args.flag("--selftest") {
            return selftest_report();
        }
        if let Some(release) = args.one("--release-form") {
            let mut report = Report::default();
            let findings = release_form_findings(release);
            for finding in &findings {
                report.err(format!("  no-heap-ratchet FAIL: {finding}"));
            }
            report.code = u8::from(!findings.is_empty());
            return report;
        }
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("  no-heap-ratchet FAIL: {e}")),
        };
        let table_text = match args.one("--table") {
            None => {
                let shown = format!("{}/{TABLE}", cx.root().display());
                match corpus.text(TABLE) {
                    Ok(Some(text)) => py::universal_newlines(text),
                    _ => {
                        return Report::refused(format!(
                            "  no-heap-ratchet FAIL: {shown} cannot be read: [Errno 2] No such \
                             file or directory: {}",
                            py::py_repr_str(&shown)
                        ))
                    }
                }
            }
            Some(path) => match read_disk(path).map(String::from_utf8) {
                Ok(Ok(text)) => py::universal_newlines(&text),
                Ok(Err(e)) => {
                    return Report::refused(format!(
                        "  no-heap-ratchet FAIL: {} cannot be read: {e}",
                        path_str(path)
                    ))
                }
                Err(e) => {
                    return Report::refused(format!(
                        "  no-heap-ratchet FAIL: {} cannot be read: {e}",
                        path_str(path)
                    ))
                }
            },
        };
        if args.flag("--declared") {
            let read = |path: &str| match corpus.text(path) {
                Ok(Some(text)) => Ok(py::universal_newlines(text)),
                _ => Err(Report::refused(format!(
                    "FileNotFoundError: [Errno 2] No such file or directory: {}",
                    py::py_repr_str(&format!("{}/{path}", cx.root().display()))
                ))),
            };
            let (test_text, program_text) = match (read(TEST_FILE), read(PROGRAM_FILE)) {
                (Ok(test), Ok(program)) => (test, program),
                (Err(report), _) | (_, Err(report)) => return report,
            };
            let findings = declared(&table_text, &test_text, Some(&program_text));
            let mut report = Report::default();
            for finding in &findings {
                report.err(format!("  no-heap-ratchet FAIL: {finding}"));
            }
            if !findings.is_empty() {
                report.code = 1;
                return report;
            }
            let rows = load_table(&table_text)
                .map(|(_, rows)| rows)
                .unwrap_or_default();
            let measured = rows.iter().filter(|(_, r)| r.ceiling.is_some()).count();
            let locked = rows.iter().filter(|(_, r)| r.locked).count();
            report.out(format!(
                "  no-heap-ratchet: {} family(ies) declared, {measured} measured, {locked} locked \
                 at 0",
                rows.len()
            ));
            return report;
        }
        let checking = args.many("--check");
        let paths = checking.or_else(|| args.many("--fill")).unwrap_or_default();
        let mut texts = Vec::new();
        for path in paths {
            match read_disk(path) {
                Ok(bytes) => texts.push(py::universal_newlines(&py::decode_replace(&bytes))),
                Err(e) => {
                    return Report::refused(format!(
                        "  no-heap-ratchet FAIL: the reading {} cannot be read: {e}",
                        path_str(path)
                    ))
                }
            }
        }
        let reading = texts.join("\n");
        if checking.is_some() {
            if let Some(profile) = args.one("--profile") {
                return Report::refused(format!(
                    "  no-heap-ratchet FAIL: the profile {} did not resolve: wz_config.py's \
                     Kconfig resolver is not ported to wz-verify",
                    path_str(profile)
                ));
            }
            return check_text(&reading, &table_text, None);
        }
        let (rows, notes) = fill(&reading, &table_text);
        let mut report = Report::default();
        let Some(rows) = rows else {
            for note in &notes {
                report.err(format!("  no-heap-ratchet FAIL: {note}"));
            }
            report.code = 1;
            return report;
        };
        for note in &notes {
            report.err(format!("  no-heap-ratchet NOTE: {note}"));
        }
        let body: Vec<String> = rows
            .iter()
            .map(|(family, row)| format!("    {}", format_row(family, row)))
            .collect();
        report.out(format!("  \"families\": {{\n{}\n  }}", body.join(",\n")));
        report
    }
}

// ---------------------------------------------------------------------------------------------
// The selftest.

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

type Case = fn() -> Result<usize, String>;

/// The selftest's groups of cases, in its order; each returns how many cases it counted.
const CASES: &[(&str, Case)] = &[
    ("least_window", case_least_window),
    ("fall", case_fall),
    ("least_zero", case_least_zero),
    ("ceiling_rounds_up", case_ceiling_rounds_up),
    ("locked", case_locked),
    ("missing_family", case_missing_family),
    ("not_measured", case_not_measured),
    ("placeholder", case_placeholder),
    ("malformed_lines", case_malformed_lines),
    ("malformed_tables", case_malformed_tables),
    ("fill", case_fill),
    ("declared", case_declared),
    ("spread", case_spread),
    ("program", case_program),
    ("capabilities", case_capabilities),
    ("release_form", case_release_form),
];

fn fixture_doc(rows: Vec<(&str, Pj)>) -> Pj {
    Pj::dict([
        ("about", Pj::s("fixture")),
        ("schema", Pj::s(SCHEMA)),
        ("tolerance", Pj::Float(0.05)),
        ("families", Pj::dict(rows)),
    ])
}

fn table(rows: Vec<(&str, Pj)>) -> String {
    dumps(&fixture_doc(rows))
}

/// `_row(ceiling)`: unlocked, owing `debt-demo`.
fn row(ceiling: f64) -> Pj {
    row_pj(Pj::Float(ceiling), false, Some("debt-demo"))
}

fn base() -> String {
    table(vec![("put-small", row(2.0)), ("get", locked_row())])
}

fn nulled() -> String {
    table(vec![
        ("put-small", row_pj(Pj::Null, false, Some(DEBT_PLACEHOLDER))),
        ("get", locked_row()),
    ])
}

struct Line {
    rounds: i64,
    nbytes: i64,
    windows: i64,
    max_allocs: Option<i64>,
    grown: i64,
}

const LINE: Line = Line {
    rounds: 100,
    nbytes: 640,
    windows: 5,
    max_allocs: None,
    grown: 0,
};

fn line_with(family: &str, allocs: i64, l: Line) -> String {
    let most = l.max_allocs.unwrap_or(allocs);
    format!(
        "{PREFIX} {family} allocs={allocs} bytes={} rounds={} windows={} max_allocs={most} \
         grown={}",
        l.nbytes, l.rounds, l.windows, l.grown
    )
}

fn line(family: &str, allocs: i64) -> String {
    line_with(family, allocs, LINE)
}

fn most(max_allocs: i64) -> Line {
    Line {
        max_allocs: Some(max_allocs),
        ..LINE
    }
}

fn clean() -> String {
    [
        "   Compiling noise".to_string(),
        format!("test allocations ... {}", line("put-small", 200)),
        line("get", 0),
        "test result: ok. 1 passed".to_string(),
    ]
    .join("\n")
}

fn swap(old: &str, new: &str) -> String {
    clean().replace(old, new)
}

fn run_caps(reading: &str, table: &str, caps: Option<&BTreeSet<String>>) -> (u8, String) {
    let report = check_text(reading, table, caps);
    (report.code, format!("{}{}", report.stdout, report.stderr))
}

fn run(reading: &str, table: &str) -> (u8, String) {
    run_caps(reading, table, None)
}

fn case_least_window() -> Result<usize, String> {
    let (status, shown) = run(&clean(), &base());
    ensure!(
        status == 0 && !shown.contains("FAIL"),
        "({status}, {shown:?})"
    );
    let (status, shown) = run(
        &swap(&line("put-small", 200), &line("put-small", 211)),
        &base(),
    );
    ensure!(
        status == 1 && shown.contains("FAIL put-small") && shown.contains("may only fall"),
        "{shown}"
    );
    let (status, shown) = run(
        &swap(&line("put-small", 200), &line("put-small", 209)),
        &base(),
    );
    ensure!(
        status == 0,
        "a reading within the tolerance failed: {shown}"
    );
    let noisy = line_with("put-small", 200, most(900));
    let (status, shown) = run(&swap(&line("put-small", 200), &noisy), &base());
    ensure!(
        status == 0 && !shown.contains("FAIL"),
        "a noisy most failed a held least: {shown}"
    );
    Ok(4)
}

fn case_fall() -> Result<usize, String> {
    let (status, shown) = run(
        &swap(&line("put-small", 200), &line("put-small", 150)),
        &base(),
    );
    ensure!(status == 0, "{shown}");
    ensure!(
        shown.contains(&format_row("put-small", &row(1.5))),
        "a fall printed no row to commit: {shown}"
    );
    let (status, shown) = run(
        &swap(&line("put-small", 200), &line("put-small", 0)),
        &base(),
    );
    ensure!(
        status == 0 && shown.contains(&format_row("put-small", &locked_row())),
        "{shown}"
    );
    Ok(2)
}

fn case_least_zero() -> Result<usize, String> {
    let reading = swap(
        &line("put-small", 200),
        &line_with("put-small", 0, most(30)),
    );
    let (status, shown) = run(&reading, &base());
    ensure!(
        status == 0 && !shown.contains(&format_row("put-small", &locked_row())),
        "{shown}"
    );
    ensure!(
        shown.contains(&format_row("put-small", &row(0.3))) && shown.contains("every window"),
        "{shown}"
    );
    Ok(1)
}

fn case_ceiling_rounds_up() -> Result<usize, String> {
    let m = Measure {
        allocs: 1,
        nbytes: 0,
        rounds: 3,
        windows: 1,
        max_allocs: 1,
        grown: 0,
    };
    ensure!(m.ceiling() == 0.334, "{}", float_repr(m.ceiling()));
    Ok(1)
}

fn case_locked() -> Result<usize, String> {
    for (least, most_) in [(1, 1), (0, 1)] {
        let reading = swap(&line("get", 0), &line_with("get", least, most(most_)));
        let (status, shown) = run(&reading, &base());
        ensure!(
            status == 1 && shown.contains("FAIL get") && shown.contains("locked at 0"),
            "({least}, {most_}, {shown:?})"
        );
    }
    let kept = Line { grown: 1, ..LINE };
    let (status, shown) = run(&swap(&line("get", 0), &line_with("get", 0, kept)), &base());
    ensure!(
        status == 1 && shown.contains("FAIL get") && shown.contains("warm-up"),
        "{shown}"
    );
    let kept = Line { grown: 2, ..LINE };
    let reading = swap(&line("put-small", 200), &line_with("put-small", 0, kept));
    let (status, shown) = run(&reading, &base());
    ensure!(
        status == 0 && !shown.contains(&format_row("put-small", &locked_row())),
        "{shown}"
    );
    ensure!(
        shown.contains(&format_row("put-small", &row(0.02))) && shown.contains("keeps none"),
        "{shown}"
    );
    Ok(4)
}

fn case_missing_family() -> Result<usize, String> {
    let (status, shown) = run(&swap(&line("get", 0), ""), &base());
    ensure!(
        status == 1 && shown.contains("FAIL get") && shown.contains("has no line"),
        "{shown}"
    );
    let reading = format!("{}\n{}", clean(), line("replay", 5));
    let (status, shown) = run(&reading, &base());
    ensure!(
        status == 1 && shown.contains("FAIL replay") && shown.contains("no row"),
        "{shown}"
    );
    Ok(2)
}

fn case_not_measured() -> Result<usize, String> {
    let (status, shown) = run(&clean(), &nulled());
    ensure!(
        status == 3 && shown.contains("NOT-MEASURED put-small"),
        "{shown}"
    );
    let filled = row_pj(Pj::Float(2.0), false, Some(DEBT_PLACEHOLDER));
    ensure!(shown.contains(&format_row("put-small", &filled)), "{shown}");
    ensure!(
        !shown.contains("PASS put-small"),
        "a null row passed: {shown}"
    );
    let not_built = format!("{PREFIX} put-small {NOT_BUILT}");
    let (status, shown) = run(&swap(&line("put-small", 200), &not_built), &base());
    ensure!(
        status == 3 && shown.contains("NOT-MEASURED put-small"),
        "{shown}"
    );
    Ok(2)
}

fn case_placeholder() -> Result<usize, String> {
    let placeholder = table(vec![
        (
            "put-small",
            row_pj(Pj::Float(2.0), false, Some(DEBT_PLACEHOLDER)),
        ),
        ("get", locked_row()),
    ]);
    let (status, shown) = run(&clean(), &placeholder);
    ensure!(status == 1 && shown.contains("register it"), "{shown}");
    Ok(1)
}

fn case_malformed_lines() -> Result<usize, String> {
    let partial = format!("{PREFIX} put-small allocs=2 bytes=3");
    let bad: Vec<(String, &str)> = vec![
        (partial.clone(), "neither"),
        (format!("{partial} rounds=100"), "neither"),
        (format!("{partial} rounds=100 windows=5"), "neither"),
        (
            format!("{partial} rounds=100 windows=5 max_allocs=2"),
            "neither",
        ),
        (line("put-small", -2), "neither"),
        (line("Put_Small", 2), "names no family"),
        (
            line_with("put-small", 2, Line { rounds: 0, ..LINE }),
            "counts no round",
        ),
        (
            line_with("put-small", 2, Line { windows: 0, ..LINE }),
            "counts no window",
        ),
        (line_with("put-small", 200, most(199)), "below its least"),
        (
            line_with(
                "put-small",
                200,
                Line {
                    windows: 1,
                    max_allocs: Some(201),
                    ..LINE
                },
            ),
            "one window",
        ),
        (
            format!("{}\n{}", line("put-small", 200), line("put-small", 200)),
            "read twice",
        ),
    ];
    let mut cases = 0;
    for (bad, needle) in &bad {
        let (status, shown) = run(&format!("{bad}\n{}", line("get", 0)), &base());
        ensure!(
            status == 1 && shown.contains(needle),
            "{} was read: {shown}",
            py::py_repr_str(bad)
        );
        cases += 1;
    }
    let (status, shown) = run("running 1 test\ntest result: ok. 1 passed", &base());
    ensure!(status == 1 && shown.contains("holds no"), "{shown}");
    Ok(cases + 1)
}

fn case_malformed_tables() -> Result<usize, String> {
    let one = |r: Pj| table(vec![("put-small", r)]);
    let mut extra = fixture_doc(Vec::new());
    extra.set_extra();
    let docs: Vec<(String, &str)> = vec![
        (
            one(row_pj(Pj::Float(1.0), true, None)),
            "locked row holds 0",
        ),
        (one(row_pj(Pj::Int(0), false, None)), "is locked"),
        (
            one(row_pj(Pj::Int(0), true, Some("debt-demo"))),
            "owes nothing",
        ),
        (one(row_pj(Pj::Float(1.0), false, None)), "names the debt"),
        (
            one(row_pj(Pj::Float(1.0), false, Some("TBD"))),
            "debt is null",
        ),
        (one(row(1.2345)), "three decimal places"),
        (
            one(row_pj(Pj::Int(-1), false, Some("debt-demo"))),
            "at least 0",
        ),
        (
            one(Pj::dict([("allocs_per_round", Pj::Int(1))])),
            "exactly the keys",
        ),
        (table(Vec::new()), "holds no family"),
        (
            dumps(&Pj::dict([("schema", Pj::s(SCHEMA))])),
            "exactly the keys",
        ),
        (dumps(&extra), "exactly the keys"),
        (r#"{"about": 1, "about": 2}"#.to_string(), "written twice"),
    ];
    let mut cases = 0;
    for (doc, needle) in &docs {
        let (status, shown) = run(&line("put-small", 0), doc);
        ensure!(
            status == 1 && shown.contains(needle),
            "a table with {} was used: {shown}",
            py::py_repr_str(needle)
        );
        cases += 1;
    }
    Ok(cases)
}

impl Pj {
    /// The fixture table with `"extra": 1` after its keys.
    fn set_extra(&mut self) {
        if let Pj::Dict(items) = self {
            items.push(("extra".to_string(), Pj::Int(1)));
        }
    }
}

fn family_row<'a>(rows: &'a Option<Vec<(String, Pj)>>, family: &str) -> Option<&'a Pj> {
    rows.as_ref().and_then(|rows| lookup(rows, family))
}

fn case_fill() -> Result<usize, String> {
    let eq = |got: Option<&Pj>, want: &Pj| got.is_some_and(|got| pyjson::py_eq(got, want));
    let (rows, notes) = fill(
        &swap(&line("put-small", 200), &line("put-small", 300)),
        &base(),
    );
    ensure!(
        eq(family_row(&rows, "put-small"), &row(2.0)) && !notes.is_empty(),
        "({rows:?}, {notes:?})"
    );
    let reading = swap(
        &line("put-small", 200),
        &line_with("put-small", 150, most(400)),
    );
    let (rows, notes) = fill(&reading, &nulled());
    let want = row_pj(Pj::Float(1.5), false, Some(DEBT_PLACEHOLDER));
    ensure!(eq(family_row(&rows, "put-small"), &want), "{rows:?}");
    ensure!(
        eq(family_row(&rows, "get"), &locked_row()) && notes.is_empty(),
        "({rows:?}, {notes:?})"
    );
    let reading = swap(&line("put-small", 200), &line_with("put-small", 0, most(7)));
    let (rows, _) = fill(&reading, &nulled());
    let want = row_pj(Pj::Float(0.07), false, Some(DEBT_PLACEHOLDER));
    ensure!(eq(family_row(&rows, "put-small"), &want), "{rows:?}");
    let (rows, notes) = fill(
        &swap(&line("get", 0), &line_with("get", 0, most(2))),
        &base(),
    );
    ensure!(
        eq(family_row(&rows, "get"), &locked_row()) && !notes.is_empty(),
        "({rows:?}, {notes:?})"
    );
    let (rows, notes) = fill("noise only", &base());
    ensure!(rows.is_none() && !notes.is_empty(), "({rows:?}, {notes:?})");
    Ok(1)
}

const TEST_TEXT: &str = concat!(
    "const FAMILIES: [(&str, Round, Part); 2] = [\n",
    "    (\"put-small\", Round::PutSmall, Part::Calling),\n",
    "    (\"get\", Round::Get, Part::Calling),\n",
    "];\n",
);
const GET_ENTRY: &str = "    (\"get\", Round::Get, Part::Calling),\n";

fn case_declared() -> Result<usize, String> {
    let found = declared(&base(), TEST_TEXT, None);
    ensure!(found.is_empty(), "{found:?}");
    let missing = declared(&base(), &TEST_TEXT.replace(GET_ENTRY, ""), None);
    ensure!(
        missing
            .iter()
            .any(|f| f.contains("family get has a row") && f.contains("measures such a family")),
        "{missing:?}"
    );
    let extra = declared(
        &base(),
        &TEST_TEXT.replace("];", "    (\"e2e\", Round::E2e, Part::All),\n];"),
        None,
    );
    ensure!(extra.iter().any(|f| f.contains("has no row")), "{extra:?}");
    ensure!(
        declared(&base(), "nothing here", None)
            .iter()
            .any(|f| f.contains("declares no family")),
        "no family read"
    );
    Ok(1)
}

fn case_spread() -> Result<usize, String> {
    let spread = TEST_TEXT.replace(
        GET_ENTRY,
        "    (\n        \"get\",\n        Round::Get,\n        Part::Calling,\n    ),\n",
    );
    let families = declared_families(&spread);
    ensure!(families == ["put-small", "get"], "{families:?}");
    let found = declared(&base(), &spread, None);
    ensure!(found.is_empty(), "{found:?}");
    Ok(1)
}

fn case_program() -> Result<usize, String> {
    let program = "#define NO_HEAP_FAMILY_DIAL \"nostd-put\"\n";
    let with_program = table(vec![
        ("put-small", row(2.0)),
        ("get", locked_row()),
        ("nostd-put", row_pj(Pj::Null, false, Some(DEBT_PLACEHOLDER))),
    ]);
    let found = declared(&with_program, TEST_TEXT, Some(program));
    ensure!(found.is_empty(), "{found:?}");
    ensure!(
        declared(&with_program, TEST_TEXT, None)
            .iter()
            .any(|f| f.contains("measures such a family")),
        "a row only the program measures passed without it"
    );
    ensure!(
        declared(&base(), TEST_TEXT, Some("nothing here"))
            .iter()
            .any(|f| f.contains("declares no family")),
        "no program family read"
    );
    Ok(1)
}

fn case_capabilities() -> Result<usize, String> {
    let caps_table = dumps(&Pj::dict([
        ("about", Pj::s("fixture")),
        ("schema", Pj::s(SCHEMA)),
        ("tolerance", Pj::Float(0.05)),
        (
            "families",
            Pj::dict([("put-small", row(2.0)), ("get", locked_row())]),
        ),
        (
            CAPABILITIES_KEY,
            Pj::dict([
                (
                    "query",
                    Pj::dict([("families", Pj::List(vec![Pj::s("get")]))]),
                ),
                (
                    "scout",
                    Pj::dict([("reason", Pj::s("src/scout.rs:10 opens no session"))]),
                ),
            ]),
        ),
    ]));
    let set =
        |names: &[&str]| -> BTreeSet<String> { names.iter().map(|n| n.to_string()).collect() };
    let (status, shown) = run_caps(&clean(), &caps_table, Some(&set(&["query", "scout"])));
    ensure!(status == 0, "{shown}");
    let (status, shown) = run_caps(
        &clean(),
        &caps_table,
        Some(&set(&["query", "scout", "connectivity"])),
    );
    ensure!(
        status == 3 && shown.contains("NOT-MEASURED capability connectivity"),
        "{shown}"
    );
    let not_built = swap(&line("get", 0), &format!("{PREFIX} get {NOT_BUILT}"));
    let (status, shown) = run_caps(&not_built, &caps_table, Some(&set(&["query"])));
    ensure!(
        status == 3 && shown.contains("NOT-MEASURED capability query"),
        "{shown}"
    );
    let uncited = caps_table.replace("src/scout.rs:10 opens no session", "opens no session");
    let (status, shown) = run_caps(&clean(), &uncited, Some(&set(&["scout"])));
    ensure!(status == 1 && shown.contains("names the code"), "{shown}");
    let (status, shown) = run(&clean(), &caps_table);
    ensure!(
        status == 0,
        "a table with capabilities read without a profile failed: {shown}"
    );
    Ok(1)
}

fn case_release_form() -> Result<usize, String> {
    let at_open = "--no-default-features --features os-host,link-udp,peer,multi-thread";
    let found = release_form_findings(at_open);
    ensure!(found.is_empty(), "{found:?}");
    let found = release_form_findings("--no-default-features --features os-host,tables-on-use-x");
    ensure!(found.is_empty(), "{found:?}");
    for on_use in [
        "--no-default-features --features os-host,tables-on-use,peer",
        "--no-default-features --features=abi/os-host,abi/tables-on-use",
    ] {
        let found = release_form_findings(on_use);
        ensure!(
            found.len() == 1 && found[0].contains("resolved to on-use"),
            "({on_use:?}, {found:?})"
        );
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(case: Case) {
        if let Err(message) = case() {
            panic!("{message}");
        }
    }

    #[test]
    fn no_heap_ratchet_grades_the_least_window() {
        holds(case_least_window);
    }

    #[test]
    fn no_heap_ratchet_prints_the_tighter_row_of_a_fall() {
        holds(case_fall);
    }

    #[test]
    fn no_heap_ratchet_keeps_a_least_of_zero_unlocked() {
        holds(case_least_zero);
    }

    #[test]
    fn no_heap_ratchet_rounds_the_ceiling_up() {
        holds(case_ceiling_rounds_up);
    }

    #[test]
    fn no_heap_ratchet_fails_a_locked_row_that_allocates() {
        holds(case_locked);
    }

    #[test]
    fn no_heap_ratchet_fails_a_family_on_one_side_only() {
        holds(case_missing_family);
    }

    #[test]
    fn no_heap_ratchet_reads_a_null_row_and_a_family_not_built_as_not_measured() {
        holds(case_not_measured);
    }

    #[test]
    fn no_heap_ratchet_fails_a_filled_row_on_the_placeholder() {
        holds(case_placeholder);
    }

    #[test]
    fn no_heap_ratchet_refuses_a_malformed_line() {
        holds(case_malformed_lines);
    }

    #[test]
    fn no_heap_ratchet_refuses_a_malformed_table() {
        holds(case_malformed_tables);
    }

    #[test]
    fn no_heap_ratchet_fills_without_loosening() {
        holds(case_fill);
    }

    #[test]
    fn no_heap_ratchet_ties_the_table_to_the_declared_families() {
        holds(case_declared);
        holds(case_spread);
        holds(case_program);
    }

    #[test]
    fn no_heap_ratchet_holds_each_capability_by_a_row() {
        holds(case_capabilities);
    }

    #[test]
    fn no_heap_ratchet_refuses_the_on_use_release_form() {
        holds(case_release_form);
    }

    #[test]
    fn no_heap_ratchet_selftest_counts_the_cases_the_script_counts() {
        let report = selftest_report();
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "no_heap_ratchet_gate selftest: 47 cases pass\n"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn no_heap_ratchet_takes_its_argv_as_argparse_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let run = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            NoHeapRatchet.main(&cx, &argv)
        };
        let none = run(&[]);
        assert_eq!(none.code, 2);
        assert!(none.stderr.ends_with(
            "no_heap_ratchet_gate.py: error: one of the arguments --selftest --declared --check \
             --fill --release-form is required\n"
        ));
        let both = run(&["--selftest", "--declared"]);
        assert!(both
            .stderr
            .ends_with("error: argument --declared: not allowed with argument --selftest\n"));
        let release = run(&["--release-form=--features os-host,tables-on-use"]);
        assert_eq!(release.code, 1);
        assert!(release.stderr.contains("resolved to on-use"));
        let at_open = run(&["--release-form", "--features os-host"]);
        assert_eq!((at_open.code, at_open.stderr.as_str()), (0, ""));
    }

    #[test]
    fn no_heap_ratchet_writes_a_path_as_pathlib_does() {
        assert_eq!(path_str("a//b/./c/"), "a/b/c");
        assert_eq!(path_str("./x"), "x");
        assert_eq!(path_str("/r/./t"), "/r/t");
    }
}
