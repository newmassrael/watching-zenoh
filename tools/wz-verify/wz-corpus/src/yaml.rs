// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A YAML document read as PyYAML's `safe_load` reads it: YAML 1.1's implicit types for a plain
//! scalar (`on`, `yes` and `off` are booleans, `0o17` a string, `017` an octal int), merge keys,
//! anchors, and a mapping's keys in their order with a repeated key's value replaced in place.
//! The values the planner reads are written back with `str()`, so a value keeps the text Python
//! gives it (`True`, `None`, `1.5`).

use yaml_rust2::parser::{Event, Parser, Tag};
use yaml_rust2::scanner::TScalarStyle;

use crate::pyre::{self, Re};
use std::collections::HashMap;
use std::sync::OnceLock;

/// A value as `yaml.safe_load` builds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Y {
    Null,
    Bool(bool),
    /// an int, kept as the decimal text Python's `str()` writes
    Int(String),
    /// a float, kept as the text Python's `str()` writes
    Float(String),
    Str(String),
    /// a timestamp, kept as the text Python's `str()` writes
    Stamp(String),
    List(Vec<Y>),
    Map(Vec<(Y, Y)>),
}

impl Y {
    /// `str(value)`.
    pub fn py_str(&self) -> String {
        match self {
            Y::Null => "None".into(),
            Y::Bool(true) => "True".into(),
            Y::Bool(false) => "False".into(),
            Y::Int(s) | Y::Float(s) | Y::Str(s) | Y::Stamp(s) => s.clone(),
            Y::List(items) => format!(
                "[{}]",
                items.iter().map(Y::py_repr).collect::<Vec<_>>().join(", ")
            ),
            Y::Map(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.py_repr(), v.py_repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    fn py_repr(&self) -> String {
        match self {
            Y::Str(s) => crate::py::py_repr_str(s),
            other => other.py_str(),
        }
    }

    /// `d.get(key)` with a str key.
    pub fn get(&self, key: &str) -> Option<&Y> {
        match self {
            Y::Map(items) => items
                .iter()
                .find(|(k, _)| matches!(k, Y::Str(s) if s == key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Python's truth of the value.
    pub fn truthy(&self) -> bool {
        match self {
            Y::Null => false,
            Y::Bool(b) => *b,
            Y::Int(s) => s != "0",
            Y::Float(s) => !matches!(s.as_str(), "0.0" | "-0.0"),
            Y::Str(s) => !s.is_empty(),
            Y::Stamp(_) => true,
            Y::List(items) => !items.is_empty(),
            Y::Map(items) => !items.is_empty(),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Y::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn resolvers() -> &'static [(Re, &'static str); 6] {
    static RES: OnceLock<[(Re, &'static str); 6]> = OnceLock::new();
    RES.get_or_init(|| {
        [
            (Re::new(r"^(?:yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF)$", pyre::NONE), "bool"),
            (
                Re::new(
                    r"^(?:[-+]?(?:[0-9][0-9_]*)\.[0-9_]*(?:[eE][-+][0-9]+)?|\.[0-9_]+(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$",
                    pyre::NONE,
                ),
                "float",
            ),
            (
                Re::new(
                    r"^(?:[-+]?0b[0-1_]+|[-+]?0[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+)$",
                    pyre::NONE,
                ),
                "int",
            ),
            (Re::new(r"^(?:~|null|Null|NULL|)$", pyre::NONE), "null"),
            (
                Re::new(
                    r"^(?:[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]|[0-9][0-9][0-9][0-9]-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?)$",
                    pyre::NONE,
                ),
                "timestamp",
            ),
            (Re::new(r"^(?:<<)$", pyre::NONE), "merge"),
        ]
    })
}

/// The tag PyYAML's resolver gives a plain scalar.
fn implicit(value: &str) -> &'static str {
    for (re, tag) in resolvers() {
        if re.fullmatch(value).is_some() {
            return tag;
        }
    }
    "str"
}

fn int_value(text: &str) -> Result<String, String> {
    let mut value: String = text.replace('_', "");
    let mut sign = "";
    if let Some(rest) = value.strip_prefix('-') {
        sign = "-";
        value = rest.to_string();
    } else if let Some(rest) = value.strip_prefix('+') {
        value = rest.to_string();
    }
    let n: i128 = if value == "0" {
        0
    } else if let Some(b) = value.strip_prefix("0b") {
        i128::from_str_radix(b, 2).map_err(|e| e.to_string())?
    } else if let Some(h) = value.strip_prefix("0x") {
        i128::from_str_radix(h, 16).map_err(|e| e.to_string())?
    } else if value.starts_with('0') {
        i128::from_str_radix(&value, 8).map_err(|e| e.to_string())?
    } else if value.contains(':') {
        let mut base = 1i128;
        let mut n = 0i128;
        for part in value.split(':').rev() {
            n += part.parse::<i128>().map_err(|e| e.to_string())? * base;
            base *= 60;
        }
        n
    } else {
        value.parse::<i128>().map_err(|e| e.to_string())?
    };
    Ok(if n == 0 {
        "0".to_string()
    } else {
        format!("{sign}{n}")
    })
}

/// `repr(float)`: the shortest text that reads back, as Python writes it.
fn float_text(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    // Python picks the form by the exponent of the shortest digits, which `{:e}` writes; a
    // logarithm rounds to the next power of ten just below one.
    let shortest = format!("{v:e}");
    let (mant, e) = shortest.split_once('e').expect("an exponent");
    let e: i32 = e.parse().expect("an int");
    if (-4..16).contains(&e) {
        // Positional from 1e-4 up to 1e16, as Rust's Debug also writes it.
        format!("{v:?}")
    } else {
        format!("{mant}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
    }
}

fn float_value(text: &str) -> String {
    let value = text.replace('_', "").to_lowercase();
    let (sign, body) = match value.strip_prefix('-') {
        Some(r) => (-1.0, r.to_string()),
        None => (1.0, value.trim_start_matches('+').to_string()),
    };
    let v = if body == ".inf" {
        f64::INFINITY
    } else if body == ".nan" {
        f64::NAN
    } else if body.contains(':') {
        let mut base = 1.0;
        let mut n = 0.0;
        for part in body.split(':').rev() {
            n += part.parse::<f64>().unwrap_or(0.0) * base;
            base *= 60.0;
        }
        n
    } else {
        body.parse::<f64>().unwrap_or(0.0)
    };
    float_text(sign * v)
}

fn scalar(value: String, style: TScalarStyle, tag: Option<&Tag>) -> Result<Y, String> {
    let kind = match tag {
        Some(t) if t.handle == "tag:yaml.org,2002:" || t.handle == "!!" => {
            match t.suffix.as_str() {
                "str" => "str",
                "int" => "int",
                "float" => "float",
                "bool" => "bool",
                "null" => "null",
                "timestamp" => "timestamp",
                other => {
                    return Err(format!(
                        "could not determine a constructor for the tag !!{other}"
                    ))
                }
            }
        }
        Some(t) if t.handle == "!" && t.suffix.is_empty() => "str",
        Some(t) => {
            return Err(format!(
                "could not determine a constructor for the tag {}{}",
                t.handle, t.suffix
            ))
        }
        None if style == TScalarStyle::Plain => implicit(&value),
        None => "str",
    };
    Ok(match kind {
        "bool" => Y::Bool(matches!(
            value.to_lowercase().as_str(),
            "yes" | "true" | "on"
        )),
        "int" => Y::Int(int_value(&value)?),
        "float" => Y::Float(float_value(&value)),
        "null" => Y::Null,
        "timestamp" => Y::Stamp(value),
        "merge" => Y::Str(value),
        _ => Y::Str(value),
    })
}

struct Builder {
    stack: Vec<(Y, Option<usize>, Option<Y>)>,
    anchors: HashMap<usize, Y>,
    doc: Option<Y>,
}

impl Builder {
    fn put(&mut self, value: Y, anchor: usize) -> Result<(), String> {
        if anchor > 0 {
            self.anchors.insert(anchor, value.clone());
        }
        match self.stack.last_mut() {
            None => self.doc = Some(value),
            Some((Y::List(items), _, _)) => items.push(value),
            Some((Y::Map(_), _, key)) => match key.take() {
                None => *key = Some(value),
                Some(k) => {
                    let Some((Y::Map(items), _, _)) = self.stack.last_mut() else {
                        unreachable!()
                    };
                    if matches!(&k, Y::Str(s) if s == "<<") {
                        merge(items, value)?;
                    } else if let Some(slot) = items.iter_mut().find(|(have, _)| *have == k) {
                        slot.1 = value;
                    } else {
                        items.push((k, value));
                    }
                }
            },
            Some(_) => unreachable!("a collection"),
        }
        Ok(())
    }
}

/// A merge key: the merged mappings' pairs go in before the mapping's own, the first merged
/// mapping winning over a later one, as PyYAML's `flatten_mapping` orders them.
fn merge(items: &mut Vec<(Y, Y)>, value: Y) -> Result<(), String> {
    let sources = match value {
        Y::Map(pairs) => vec![pairs],
        Y::List(maps) => {
            let mut out = vec![];
            for m in maps.into_iter().rev() {
                match m {
                    Y::Map(pairs) => out.push(pairs),
                    _ => return Err("expected a mapping for merging".into()),
                }
            }
            out
        }
        _ => return Err("expected a mapping or list of mappings for merging".into()),
    };
    let own = std::mem::take(items);
    for (k, v) in sources.into_iter().flatten().chain(own) {
        if let Some(slot) = items.iter_mut().find(|(have, _)| *have == k) {
            slot.1 = v;
        } else {
            items.push((k, v));
        }
    }
    Ok(())
}

/// `yaml.safe_load(text)` of a one-document text; an empty text is None.
pub fn safe_load(text: &str) -> Result<Y, String> {
    let mut parser = Parser::new_from_str(text);
    let mut b = Builder {
        stack: vec![],
        anchors: HashMap::new(),
        doc: None,
    };
    let mut documents = 0;
    loop {
        let (event, _) = parser.next_token().map_err(|e| e.to_string())?;
        match event {
            Event::StreamEnd => break,
            Event::DocumentStart => {
                documents += 1;
                if documents > 1 {
                    return Err("expected a single document in the stream".into());
                }
            }
            Event::Scalar(value, style, anchor, tag) => {
                b.put(scalar(value, style, tag.as_ref())?, anchor)?
            }
            Event::Alias(id) => {
                let value = b.anchors.get(&id).cloned().ok_or("found undefined alias")?;
                b.put(value, 0)?;
            }
            Event::SequenceStart(anchor, _) => b.stack.push((Y::List(vec![]), Some(anchor), None)),
            Event::MappingStart(anchor, _) => b.stack.push((Y::Map(vec![]), Some(anchor), None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let (value, anchor, _) = b.stack.pop().ok_or("an end with no start")?;
                b.put(value, anchor.unwrap_or(0))?;
            }
            _ => {}
        }
    }
    Ok(b.doc.unwrap_or(Y::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    // CPython 3.12's `repr` of each value; the two just below 1e-4 and 1e16 are where a
    // logarithm reads the next power of ten.
    #[test]
    fn yaml_a_float_is_written_as_pythons_repr() {
        let cases = [
            (9999999999999998.0, "9999999999999998.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (1e15, "1000000000000000.0"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (9.999999999999999e-5, "9.999999999999999e-05"),
            (1e22, "1e+22"),
            (1e-300, "1e-300"),
            (5e-324, "5e-324"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (0.1, "0.1"),
            (123.0, "123.0"),
            (f64::MAX, "1.7976931348623157e+308"),
            (-2.5e-7, "-2.5e-07"),
            (12345678901234567890.0, "1.2345678901234567e+19"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (v, python) in cases {
            assert_eq!(float_text(v), python, "{v:e}");
        }
    }

    #[test]
    fn yaml_plain_scalars_resolve_as_yaml_1_1() {
        let doc = safe_load(
            "on: push\na: yes\nb: 017\nc: 0x1f\nd: '1'\ne: 1.50\nf: ~\ng: 1_000\nh: 3e5\n",
        )
        .unwrap();
        let Y::Map(items) = &doc else { panic!() };
        assert_eq!(items[0].0, Y::Bool(true));
        assert_eq!(doc.get("a"), Some(&Y::Bool(true)));
        assert_eq!(doc.get("b").map(Y::py_str).as_deref(), Some("15"));
        assert_eq!(doc.get("c").map(Y::py_str).as_deref(), Some("31"));
        assert_eq!(doc.get("d"), Some(&Y::Str("1".into())));
        assert_eq!(doc.get("e").map(Y::py_str).as_deref(), Some("1.5"));
        assert_eq!(doc.get("f"), Some(&Y::Null));
        assert_eq!(doc.get("g").map(Y::py_str).as_deref(), Some("1000"));
        assert_eq!(doc.get("h"), Some(&Y::Str("3e5".into())));
    }

    #[test]
    fn yaml_merge_keys_and_repeated_keys_follow_pyyaml() {
        let doc =
            safe_load("base: &b\n  x: 1\n  y: 2\nuse:\n  <<: *b\n  y: 3\nr: 1\nr: 2\n").unwrap();
        let u = doc.get("use").unwrap();
        assert_eq!(u.get("x").map(Y::py_str).as_deref(), Some("1"));
        assert_eq!(u.get("y").map(Y::py_str).as_deref(), Some("3"));
        assert_eq!(doc.get("r").map(Y::py_str).as_deref(), Some("2"));
        let Y::Map(items) = &doc else { panic!() };
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn yaml_block_scalars_keep_their_lines() {
        let doc = safe_load("run: |\n  a\n  b\nfold: >-\n  a\n  b\n").unwrap();
        assert_eq!(doc.get("run").and_then(Y::as_str), Some("a\nb\n"));
        assert_eq!(doc.get("fold").and_then(Y::as_str), Some("a b"));
    }
}
