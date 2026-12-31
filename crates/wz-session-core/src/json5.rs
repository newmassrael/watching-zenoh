// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y842 — the READ direction of [`json`](crate::json), which had only ever
//! emitted.
//!
//! ## Why a parser at all
//!
//! A stock zenoh node is configured by a JSON5 document (`zenohd -c
//! <file>.json5`), and an operator replacing a zenoh node already has that
//! file. Until this module wz could only ever WRITE one
//! (`wz_runtime_tokio::zenoh_config::ZenohNodeConfig::to_json5`), so the
//! config an operator holds was not an input to anything — every wz setting
//! arrived as a bespoke command-line flag. A drop-in that cannot read the
//! deployment's own configuration is not a drop-in.
//!
//! ## Why hand-rolled, and why numbers stay text
//!
//! No `serde_json` / `json5` dependency: this crate is `no_std` + `alloc` and
//! carries its own emitters for the same reason. The consequence that matters
//! is in `Json5Value::Number`, which holds the number's SOURCE TEXT rather
//! than an `f64`. A config carries `batch_size: 65535` and `lease: 10000`, and
//! those are a `u16` and a `u64` at the far end; routing them through a binary
//! float would make the parser the place where an exact integer could be lost,
//! on a target where floats may not exist at all. The consumer parses the text
//! into the type it actually wants, which is also the only place that knows
//! what that type is.
//!
//! ## What "JSON5" means here
//!
//! The whole grammar of <https://spec.json5.org>, as [`json5_lex`](crate::json5_lex)
//! reads it: a document a zenoh node reads its config from is read here too. What
//! the grammar does not hold is REFUSED with an offset rather than guessed at — a
//! config parser that silently accepts what it does not understand is how an
//! operator ends up running a node that ignored half its own file.
//!
//! Strict JSON is a subset of JSON5, so this also reads the output of
//! `Json5Value`'s own emitters and of `to_json5`.
//!
//! (Both names above are CODE SPANS rather than intra-doc links, and
//! deliberately: this module is `alloc`-gated, and a link from a cfg-gated
//! module doc to its own item does not resolve under the doc-link budget lane's
//! feature set — measured at 273 -> 275 when they were written as links. The
//! budget is the wrong thing to move; see the pre-push gate's own note.)

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::bounded::{
    heap_rows, heap_text_copy, push_heap_row, push_heap_text, wipe_text, CapacityFull,
};
use crate::text_out::{HeapText, TextOut};

/// A parsed JSON5 document node.
///
/// `Object` keeps its entries as an ordered `Vec` rather than a map: a config
/// document's key order is meaningful to a human diffing it against the
/// reference, and a duplicate key is a defect this type can still represent
/// (and [`Json5Value::get`] resolves last-wins, which is what every JSON
/// reader does).
///
/// `Eq` as well as `PartialEq` (R2802): every variant holds text, a bool or
/// more of itself -- `Number` keeps its SOURCE TEXT, not a float -- so the
/// derived equality is already total, and a config type that carries a value
/// (`StorageConfig::volume_cfg`) keeps the `Eq` it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json5Value {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// A number, held as its SOURCE TEXT — see the module doc. Decimal, hex
    /// (`0x1f`), a leading sign and an exponent all reach the consumer
    /// verbatim.
    Number(String),
    /// A string, with escapes already resolved.
    String(String),
    /// An array.
    Array(Vec<Json5Value>),
    /// An object, in source order.
    Object(Vec<(String, Json5Value)>),
}

/// Why a document could not be read. R2824: defined with the lexer, which has
/// no allocator and is where every error is raised.
pub use crate::json5_lex::Json5Error;
use crate::json5_lex::{Json5Keyword, Json5Str, Lexer};

impl Json5Value {
    /// Overwrite the text of every value of this document, the names of its members left: a
    /// holder's last act on a document that can state a private key or a password. What is left
    /// is of the document's shape, its texts empty.
    pub fn wipe(&mut self) {
        match self {
            Self::Null | Self::Bool(_) => {}
            Self::Number(text) | Self::String(text) => wipe_text(text),
            Self::Array(items) => items.iter_mut().for_each(Self::wipe),
            Self::Object(members) => members.iter_mut().for_each(|(_, value)| value.wipe()),
        }
    }

    /// The value at a `/`-separated leaf path, or `None` if any step is absent
    /// or not an object. `""` addresses the root.
    pub fn get(&self, path: &str) -> Option<&Json5Value> {
        let mut cur = self;
        if path.is_empty() {
            return Some(cur);
        }
        for step in path.split('/') {
            let Json5Value::Object(entries) = cur else {
                return None;
            };
            // Last-wins on a duplicate key, matching every JSON reader.
            cur = entries
                .iter()
                .rev()
                .find(|(k, _)| k == step)
                .map(|(_, v)| v)?;
        }
        Some(cur)
    }

    /// Every LEAF path in this document, in `a/b/c` form, sorted.
    ///
    /// A leaf is anything that is not a non-empty object: a scalar, an array,
    /// and an EMPTY object (which has no leaves under it but is still a thing
    /// the document said). This is the shape a coverage census compares
    /// against an upstream document's own key set.
    ///
    /// The ROOT is never a path, even when it is itself a leaf: `{}` and `5`
    /// both yield NOTHING rather than one empty string. A caller partitioning
    /// these against a known-key set would otherwise have to special-case an
    /// empty document, and the one that did not treated `{}` as an unknown key
    /// (measured, on the first run of the config reader's own tests).
    pub fn leaf_paths(&self) -> Vec<String> {
        let mut out: Vec<String> = self.leaf_entries().into_iter().map(|(p, _)| p).collect();
        out.sort();
        out
    }

    /// Every leaf of this document as `(path, value)`, in DOCUMENT ORDER.
    ///
    /// The same walk [`leaf_paths`](Self::leaf_paths) reports, carrying the
    /// value it found instead of only where it was. That difference is
    /// load-bearing rather than a convenience: a caller holding only the paths
    /// has to look each one back up with [`get`](Self::get), which SPLITS on
    /// `/` — so a leaf whose own key CONTAINS a slash (`{"connect/endpoints":
    /// [...]}`, the flat spelling a C caller's `Z_CONFIG_*` keys are written
    /// in) yields a path that then resolves to nothing. The walk knows the
    /// value; a re-lookup has to guess how the path was spelled, and the two
    /// spellings are indistinguishable once joined.
    ///
    /// Order is the document's, not sorted, because a caller loading these into
    /// a store wants last-wins on a duplicate to mean the same thing it means in
    /// [`get`](Self::get) — the LAST one written.
    pub fn leaf_entries(&self) -> Vec<(String, &Json5Value)> {
        let mut out = Vec::new();
        self.walk_leaves(&mut String::new(), &mut out);
        out
    }

    /// [`leaf_entries`](Self::leaf_entries) one leaf at a time, with no list made: `visit` is handed
    /// each leaf's path and value in document order, the paths written below `below` (`""` for
    /// the root, which is never a path itself). The path is held in a heap text that asks the heap
    /// for its room, so a heap with no room for it ends the walk with `E`'s word for that, and an
    /// `Err` of `visit` ends it with that.
    pub fn try_for_each_leaf<E: From<CapacityFull<()>>>(
        &self,
        below: &str,
        mut visit: impl FnMut(&str, &Json5Value) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut prefix = String::new();
        push_heap_text(&mut prefix, below)?;
        self.try_walk_leaves(&mut prefix, &mut visit)
    }

    fn try_walk_leaves<E: From<CapacityFull<()>>>(
        &self,
        prefix: &mut String,
        visit: &mut impl FnMut(&str, &Json5Value) -> Result<(), E>,
    ) -> Result<(), E> {
        match self {
            Json5Value::Object(entries) if !entries.is_empty() => {
                for (key, value) in entries {
                    let restore = prefix.len();
                    if !prefix.is_empty() {
                        push_heap_text(prefix, "/")?;
                    }
                    push_heap_text(prefix, key)?;
                    let walked = value.try_walk_leaves(prefix, visit);
                    // SAFETY: `restore` is a length the text had, so it ends a whole character.
                    unsafe { prefix.as_mut_vec().truncate(restore) };
                    walked?;
                }
                Ok(())
            }
            _ if prefix.is_empty() => Ok(()),
            _ => visit(prefix, self),
        }
    }

    /// A copy of this value on the heap of its own, or the refusal of the heap: each text and
    /// each sequence of the copy asks the heap for its room, so a heap with no room for it is an
    /// answer, where `clone` would end the program.
    pub fn try_clone(&self) -> Result<Json5Value, CapacityFull<()>> {
        let mut copy = Json5Value::Null;
        self.copy_to(&mut copy)?;
        Ok(copy)
    }

    /// Writes a copy of this value at `to`, over what lies there. A refusal leaves there what was
    /// copied before it.
    // Each part is copied where it stays, so a refusal at any depth lets go of nothing: the one holder
    // of the whole does, where a copy handed up from each depth was let go of at every step of it.
    #[inline(never)]
    fn copy_to(&self, to: &mut Json5Value) -> Result<(), CapacityFull<()>> {
        let text = |text: &str| heap_text_copy(text).ok_or(CapacityFull(()));
        *to = match self {
            Json5Value::Null => Json5Value::Null,
            Json5Value::Bool(value) => Json5Value::Bool(*value),
            Json5Value::Number(number) => Json5Value::Number(text(number)?),
            Json5Value::String(string) => Json5Value::String(text(string)?),
            Json5Value::Array(items) => Json5Value::Array(heap_rows(items.len())?),
            Json5Value::Object(entries) => Json5Value::Object(heap_rows(entries.len())?),
        };
        match (self, to) {
            (Json5Value::Array(items), Json5Value::Array(copy)) => {
                for item in items {
                    push_heap_row(copy, Json5Value::Null).map_err(|_| CapacityFull(()))?;
                    if let Some(place) = copy.last_mut() {
                        item.copy_to(place)?;
                    }
                }
            }
            (Json5Value::Object(entries), Json5Value::Object(copy)) => {
                for (key, value) in entries {
                    let member = (text(key)?, Json5Value::Null);
                    push_heap_row(copy, member).map_err(|_| CapacityFull(()))?;
                    if let Some((_, place)) = copy.last_mut() {
                        value.copy_to(place)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn walk_leaves<'a>(&'a self, prefix: &mut String, out: &mut Vec<(String, &'a Json5Value)>) {
        match self {
            Json5Value::Object(entries) if !entries.is_empty() => {
                for (k, v) in entries {
                    let restore = prefix.len();
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(k);
                    v.walk_leaves(prefix, out);
                    prefix.truncate(restore);
                }
            }
            _ => {
                if !prefix.is_empty() {
                    out.push((prefix.clone(), self));
                }
            }
        }
    }

    /// This value as JSON5 TEXT — the inverse of [`parse`], and what makes it
    /// one is the property `parse(v.to_json5_text()) == Ok(v)` rather than a
    /// resemblance.
    ///
    /// COMPACT, with no whitespace between tokens, because the caller this
    /// exists for is a machine: a config door handing ONE value back across a C
    /// ABI, which would otherwise have to strip layout it never asked for. The
    /// document a HUMAN reads is `ZenohNodeConfig::to_json5`'s job — it lays
    /// out zenoh's own key order and carries its comments — and the two are
    /// different products rather than two spellings of one.
    ///
    /// Strings and object keys go through [`crate::json::escape_into`], the
    /// workspace's one JSON string escaper, rather than a local `format!`: an
    /// emitter that hand-rolls its escaping is precisely what that module's
    /// header was written to prevent, and a config value can carry any byte a
    /// caller wrote. `Number` is emitted as the SOURCE TEXT it holds, so `0x1f`
    /// comes back as `0x1f` — the parser kept the spelling exactly so a re-emit
    /// would not have to invent one.
    pub fn to_json5_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Numbers::Source);
        out
    }

    /// [`to_json5_text`](Self::to_json5_text) on a heap text that asks for its room: the text,
    /// or the refusal of the heap.
    pub fn try_to_json5_text(&self) -> Result<String, CapacityFull<()>> {
        let mut out = HeapText::new();
        self.write_json5_text(&mut out);
        out.finish()
    }

    /// The text [`to_json5_text`](Self::to_json5_text) makes, written into `out`: a sink that
    /// refuses what it has no room for records it, as a [`TextOut`] does.
    pub fn write_json5_text<W: TextOut + ?Sized>(&self, out: &mut W) {
        self.write(out, Numbers::Source);
    }

    /// This value as STRICT JSON (R2804): [`to_json5_text`](Self::to_json5_text)
    /// with every number respelled the way JSON spells it.
    ///
    /// The two differ only in numbers, and only for the spellings JSON5 admits
    /// and JSON does not -- a leading `+`, a hex literal, a bare leading or
    /// trailing `.` -- and a leading zero of a number built by hand. Carried verbatim into a document a JSON
    /// reader parses, one of those makes the whole document unreadable; the
    /// admin plane's storage bodies are such documents, and upstream renders
    /// the same config through `serde_json`, which only ever writes decimal.
    /// So a JSON body takes this, and a caller that hands a value back as JSON5
    /// keeps the source spelling.
    pub fn to_json_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Numbers::Json);
        out
    }

    /// This value as the bytes upstream writes for it when it holds the same
    /// document as a `serde_json::Value` — a config subtree it keeps opaque and
    /// later serves back, such as `metadata` in the adminspace's `local_data`.
    ///
    /// ## Why a third rendering
    ///
    /// [`to_json_text`](Self::to_json_text) keeps the document's KEY ORDER and
    /// the digits it wrote. Upstream keeps neither, because the value passes
    /// through two crates on the way. The pin reads a config with `json5`
    /// (`commons/zenoh-config/src/lib.rs` @ `json5::Deserializer::from_str(`)
    /// into a field typed `serde_json::Value` (@ `metadata: Value,`), and
    /// writes it back with `serde_json`, which the pin builds WITHOUT
    /// `preserve_order`. So:
    ///
    /// * an object's keys come out SORTED (its map is a `BTreeMap`), and a
    ///   duplicate key keeps its LAST value;
    /// * a number is whatever `json5` turned it into. `json5` 0.4.1's
    ///   `deserialize_any` reads a literal with no `.` and no exponent (or any
    ///   hex literal) as an `i64` — hex through a `u32` parse — and everything
    ///   else as an `f64`, which `serde_json` then writes through `zmij`: `1.50`
    ///   comes back as `1.5` and `1e3` as `1000.0`.
    ///
    /// Two documents that differ only in those respects are the same value to
    /// upstream and must produce the same bytes here, or a consumer comparing a
    /// wz node against a zenoh node reads a difference that is not there.
    ///
    /// ## Why it can fail
    ///
    /// Three number spellings that this crate's parser accepts, `json5`
    /// refuses: a hex literal wider than `u32`, an integer outside `i64`, and
    /// a finite-looking literal that overflows `f64` (`1e400`). A zenoh node
    /// refuses the whole config for any of them, so a caller honouring the key
    /// has to refuse it too, rather than serve a value the reference node
    /// never started with. The error names the literal. `NaN` and `Infinity`
    /// are `null`, as `serde_json` writes the floats `json5` reads them as; one
    /// written with a `+` is the integer refusal, as it is `json5`'s.
    pub fn to_upstream_value_json_text(&self) -> Result<String, UpstreamNumberError> {
        let mut out = String::new();
        self.write_upstream_value(&mut out)?;
        Ok(out)
    }

    fn write_upstream_value(&self, out: &mut String) -> Result<(), UpstreamNumberError> {
        match self {
            Json5Value::Number(text) => write_upstream_number(text, out)?,
            Json5Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_upstream_value(out)?;
                }
                out.push(']');
            }
            Json5Value::Object(entries) => {
                // Insert in document order: a later duplicate replaces the
                // earlier one, which is what `serde_json`'s map visitor does.
                let mut members = alloc::collections::BTreeMap::new();
                for (key, value) in entries {
                    members.insert(key.as_str(), value);
                }
                out.push('{');
                for (i, (key, value)) in members.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    crate::json::escape_into(key, out);
                    out.push(':');
                    value.write_upstream_value(out)?;
                }
                out.push('}');
            }
            Json5Value::Null | Json5Value::Bool(_) | Json5Value::String(_) => {
                self.write(out, Numbers::Json)
            }
        }
        Ok(())
    }

    fn write<W: TextOut + ?Sized>(&self, out: &mut W, numbers: Numbers) {
        match self {
            Json5Value::Null => out.push_str("null"),
            Json5Value::Bool(true) => out.push_str("true"),
            Json5Value::Bool(false) => out.push_str("false"),
            Json5Value::Number(text) => match numbers {
                Numbers::Source => out.push_str(text),
                Numbers::Json => write_json_number(text, out),
            },
            Json5Value::String(text) => crate::json::escape_into(text, out),
            Json5Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out, numbers);
                }
                out.push(']');
            }
            Json5Value::Object(entries) => {
                out.push('{');
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    crate::json::escape_into(key, out);
                    out.push(':');
                    value.write(out, numbers);
                }
                out.push('}');
            }
        }
    }
}

/// How [`Json5Value::write`] spells a number: as the document wrote it, or as
/// JSON requires.
#[derive(Clone, Copy)]
enum Numbers {
    Source,
    Json,
}

/// A number the parser accepted, respelled as JSON: no `+`, hex as decimal, a
/// `0` before a bare leading `.` and after a bare trailing one, no leading
/// zeros. The value is unchanged in every case -- this moves spelling, never
/// magnitude. A hex literal too wide for 128 bits has no exact JSON integer
/// here, and is written as the JSON STRING of its source text rather than as a
/// number rounded on the way. `Infinity` and `NaN`, which JSON has no number for,
/// are `null`, as upstream's writer has them.
fn write_json_number<W: TextOut + ?Sized>(text: &str, out: &mut W) {
    let (negative, body) = if let Some(rest) = text.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix('+') {
        (false, rest)
    } else {
        (false, text)
    };
    if matches!(body, "Infinity" | "NaN") {
        out.push_str("null");
        return;
    }
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        match u128::from_str_radix(hex, 16) {
            Ok(n) => {
                if negative && n != 0 {
                    out.push('-');
                }
                push_u128(out, n);
            }
            Err(_) => crate::json::escape_into(text, out),
        }
        return;
    }
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => body.split_at(at),
        None => (body, ""),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((int, frac)) => (int, Some(frac)),
        None => (mantissa, None),
    };
    let int = int.trim_start_matches('0');
    if negative {
        out.push('-');
    }
    out.push_str(if int.is_empty() { "0" } else { int });
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(if frac.is_empty() { "0" } else { frac });
    }
    out.push_str(exponent);
}

/// Append `n` in decimal, as `{n}` prints it, with no allocation: its digits are written from the
/// last into a buffer of the stack.
fn push_u128<W: TextOut + ?Sized>(out: &mut W, mut n: u128) {
    // `u128::MAX` is 39 digits long.
    let mut digits = [0u8; 39];
    let mut start = digits.len();
    loop {
        start = start.saturating_sub(1);
        if let Some(digit) = digits.get_mut(start) {
            *digit = b'0'.saturating_add((n % 10) as u8);
        }
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.push_str(core::str::from_utf8(digits.get(start..).unwrap_or_default()).unwrap_or_default());
}

/// A number literal upstream's config parser refuses, so a document holding it
/// is one a zenoh node does not start on. See
/// [`Json5Value::to_upstream_value_json_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpstreamNumberError {
    /// A hex literal wider than `u32`: `json5` parses hex through
    /// `u32::from_str_radix`.
    HexWiderThanU32(String),
    /// An integer literal outside `i64`, or one spelled in a way `i64`'s parser
    /// refuses (a sign before a hex prefix).
    NotAnI64(String),
    /// A fractional or exponent literal that overflows `f64`, which `json5`
    /// refuses as "too large" rather than reading as infinity.
    OverflowsF64(String),
}

impl core::fmt::Display for UpstreamNumberError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            UpstreamNumberError::HexWiderThanU32(text) => {
                write!(f, "hex literal `{text}` is wider than 32 bits")
            }
            UpstreamNumberError::NotAnI64(text) => {
                write!(f, "integer literal `{text}` is not a 64-bit signed integer")
            }
            UpstreamNumberError::OverflowsF64(text) => {
                write!(f, "number literal `{text}` is too large for a 64-bit float")
            }
        }
    }
}

/// One number the way `json5` 0.4.1 reads it and `serde_json` writes it.
///
/// The split is `json5`'s own `is_int`: no `.`, and no exponent unless the
/// literal is hex (where `e` is a digit), reads as an `i64`; everything else
/// reads as an `f64`. A literal starting `0x`/`0X` is hex — only unsigned,
/// because the test is on the literal's first two bytes, so `-0x1` falls to
/// `i64`'s parser, which refuses it.
fn write_upstream_number(text: &str, out: &mut String) -> Result<(), UpstreamNumberError> {
    // `json5` reads these four as a non-finite `f64`, and `serde_json`'s value
    // visitor turns a non-finite float into `null`.
    if matches!(text, "Infinity" | "-Infinity" | "NaN" | "-NaN") {
        out.push_str("null");
        return Ok(());
    }
    // A prefix read as text, not cut at a byte: a number's text may hold any character.
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .filter(|digits| !digits.is_empty());
    let integral = !text.contains('.') && (hex.is_some() || !text.contains(['e', 'E']));
    if integral {
        let value = if let Some(digits) = hex {
            match u32::from_str_radix(digits, 16) {
                Ok(n) => i64::from(n),
                Err(_) => return Err(UpstreamNumberError::HexWiderThanU32(text.into())),
            }
        } else {
            match text.parse::<i64>() {
                Ok(n) => n,
                Err(_) => return Err(UpstreamNumberError::NotAnI64(text.into())),
            }
        };
        out.push_str(&value.to_string());
        return Ok(());
    }
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => {
            write_zmij_f64(value, out);
            Ok(())
        }
        _ => Err(UpstreamNumberError::OverflowsF64(text.into())),
    }
}

/// A finite `f64` laid out the way `serde_json` writes one at the pin.
///
/// The pin's `serde_json` (1.0.151) formats a float with `zmij` 1.0.23
/// (`serde_json` `src/ser.rs` @ `let mut buffer = zmij::Buffer::new();`), and
/// NOT with `ryu`, which older `serde_json` used. The two agree on the digits
/// and differ in the layout: `zmij` writes a positive exponent with its sign
/// (`1e+30`, where `ryu` writes `1e30`). That difference was found by this
/// function's own oracle test, which is why the layout below is `zmij`'s.
///
/// The DIGITS come from `core`'s shortest round-trip formatting (`{:e}`):
/// `zmij`, like `core`, writes the shortest decimal that reads back to the same
/// bits. The LAYOUT is `zmij`'s `write`, branch for branch, keyed on `exp`, the
/// exponent of the scientific form (`d.ddd × 10^exp`):
///
/// * `exp` in `-5..=15` (`FIXED_DEC_EXP` for `f64`) is written in fixed
///   notation — `12340000000.0`, `12.34` or `0.001234`;
/// * anything else as `d.ddd` (just `d` for a single digit), then `e`, the
///   exponent's sign, and its digits without padding — `1.234e+33`, `1e-7`.
fn write_zmij_f64(value: f64, out: &mut String) {
    if value.is_sign_negative() {
        out.push('-');
    }
    if value == 0.0 {
        out.push_str("0.0");
        return;
    }
    let sci = alloc::format!("{:e}", value.abs());
    let (mantissa, exponent) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let length = digits.len() as isize;
    let exp = exponent.parse::<isize>().unwrap_or(0);
    if (-5..=15).contains(&exp) {
        if length.saturating_sub(1) <= exp {
            // 1234e7 -> 12340000000.0
            out.push_str(&digits);
            for _ in length..=exp {
                out.push('0');
            }
            out.push_str(".0");
        } else if 0 <= exp {
            // 1234e-2 -> 12.34
            // Below the digits' length in this arm, and the digits are ASCII.
            let point = exp.saturating_add(1) as usize;
            let (whole, fraction) = digits
                .split_at_checked(point)
                .unwrap_or((digits.as_str(), ""));
            out.push_str(whole);
            out.push('.');
            out.push_str(fraction);
        } else {
            // 1234e-6 -> 0.001234
            out.push_str("0.");
            for _ in exp.saturating_add(1)..0 {
                out.push('0');
            }
            out.push_str(&digits);
        }
        return;
    }
    // 1234e30 -> 1.234e+33
    let (first, rest) = digits.split_at_checked(1).unwrap_or((digits.as_str(), ""));
    out.push_str(first);
    if length > 1 {
        out.push('.');
        out.push_str(rest);
    }
    out.push_str(if exp >= 0 { "e+" } else { "e-" });
    out.push_str(&exp.unsigned_abs().to_string());
}

/// Read a JSON5 document.
///
/// Trailing content after the top-level value is an error: a config file with
/// a second document glued on is a mistake, not two configs.
pub fn parse(input: &str) -> Result<Json5Value, Json5Error> {
    let mut p = Parser {
        lex: Lexer::new(input),
    };
    p.lex.skip_trivia()?;
    let value = p.value()?;
    p.lex.skip_trivia()?;
    if !p.lex.at_end() {
        return Err(p.lex.err("end of document"));
    }
    Ok(value)
}

/// The TREE BUILDER. R2824: every scan is the lexer's (`json5_lex`), which a
/// no-heap reader walks too; what is left here is only the part that needs a
/// heap — collecting members and elements, and decoding strings into `String`.
struct Parser<'a> {
    lex: Lexer<'a>,
}

impl Parser<'_> {
    /// A scanned string into a heap text. The scan checked the text, so the only failure left is
    /// the heap's, which answers [`Json5Error::NO_ROOM`].
    fn decode(&self, s: &Json5Str<'_>) -> Result<String, Json5Error> {
        // No escape spells more bytes than it is written in, so the text never grows out of this
        // block, which would keep part of a secret it holds.
        let mut out = HeapText::with_room(s.raw().len());
        s.decode_into(&mut out)?;
        out.finish().map_err(|_| self.lex.err(Json5Error::NO_ROOM))
    }

    fn value(&mut self) -> Result<Json5Value, Json5Error> {
        match self.lex.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"' | b'\'') => {
                let s = self.lex.string()?;
                Ok(Json5Value::String(self.decode(&s)?))
            }
            Some(_) if self.lex.at_number() => {
                let number = heap_text_copy(self.lex.number()?);
                number
                    .map(Json5Value::Number)
                    .ok_or_else(|| self.lex.err(Json5Error::NO_ROOM))
            }
            Some(_) => Ok(match self.lex.keyword()? {
                Json5Keyword::True => Json5Value::Bool(true),
                Json5Keyword::False => Json5Value::Bool(false),
                Json5Keyword::Null => Json5Value::Null,
            }),
            None => Err(self.lex.err("a value")),
        }
    }

    fn object(&mut self) -> Result<Json5Value, Json5Error> {
        self.lex.bump(); // '{'
        let mut entries = Vec::new();
        while let Some(name) = self.lex.next_member()? {
            let key = self.decode(&name)?;
            let value = self.value()?;
            push_heap_row(&mut entries, (key, value))
                .map_err(|_| self.lex.err(Json5Error::NO_ROOM))?;
            self.lex.skip_trivia()?;
            match self.lex.peek() {
                Some(b',') => self.lex.bump(),
                Some(b'}') => {}
                _ => return Err(self.lex.err(", or } after a member")),
            }
        }
        Ok(Json5Value::Object(entries))
    }

    fn array(&mut self) -> Result<Json5Value, Json5Error> {
        self.lex.bump(); // '['
        let mut items = Vec::new();
        loop {
            self.lex.skip_trivia()?;
            match self.lex.peek() {
                Some(b']') => {
                    self.lex.bump();
                    return Ok(Json5Value::Array(items));
                }
                None => return Err(self.lex.err("] closing an array")),
                _ => {}
            }
            let item = self.value()?;
            push_heap_row(&mut items, item).map_err(|_| self.lex.err(Json5Error::NO_ROOM))?;
            self.lex.skip_trivia()?;
            match self.lex.peek() {
                Some(b',') => self.lex.bump(),
                Some(b']') => {}
                _ => return Err(self.lex.err(", or ] after an element")),
            }
        }
    }
}

/// Parse a [`Json5Value::Number`]'s source text as a `u64`, honouring a `0x`
/// prefix and a redundant leading `+`.
///
/// Separate from the parser on purpose (see the module doc): the type belongs
/// to the consumer, and this is the shared implementation of the one the
/// config surface needs. `None` for a non-integer, a negative, or an overflow.
pub fn number_as_u64(text: &str) -> Option<u64> {
    let body = text.strip_prefix('+').unwrap_or(text);
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    body.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn obj(v: &Json5Value) -> &Vec<(String, Json5Value)> {
        match v {
            Json5Value::Object(e) => e,
            other => panic!("not an object: {other:?}"),
        }
    }

    /// Every text of a document is emptied, at any depth, its shape and names left. Turned red by a
    /// wipe that passes over a member of an object or an item of a list.
    #[test]
    fn a_wiped_document_holds_no_text() {
        let mut document =
            parse(r#"{ a: "secret", b: [1.5, ["x"], null], c: { d: "y", e: true } }"#).unwrap();
        document.wipe();
        let empty = || Json5Value::String(String::new());
        assert_eq!(document.get("a"), Some(&empty()));
        assert_eq!(
            document.get("b"),
            Some(&Json5Value::Array(vec![
                Json5Value::Number(String::new()),
                Json5Value::Array(vec![empty()]),
                Json5Value::Null,
            ]))
        );
        assert_eq!(document.get("c/d"), Some(&empty()));
        assert_eq!(document.get("c/e"), Some(&Json5Value::Bool(true)));
    }

    /// A decoded text lies in the one block it was given, whatever its escapes. Turned red by an
    /// escape that spells more bytes than it is written in, or a text that is given no room first.
    #[test]
    fn a_decoded_text_never_outgrows_its_room() {
        for raw in [r"\n\n\n\n\n\n\n\n\n\n", r"\u00e9\u20ac\t\\", "a\\\nb", ""] {
            let read = parse(&alloc::format!("\"{raw}\"")).unwrap();
            let Json5Value::String(text) = read else {
                panic!("a string")
            };
            assert!(text.capacity() <= raw.len(), "{raw}: {}", text.capacity());
        }
    }

    /// The fallible copy and text agree with `clone` and `to_json5_text` on a document that
    /// reaches every variant, an escape and a hex number. Turned red by a copy that drops a member
    /// or element, or a text that respells what the infallible one writes.
    #[test]
    fn the_fallible_copy_and_text_agree_with_clone_and_to_json5_text() {
        let doc = parse(r#"{a: [1, 0x1f, "x\ny", true, null, {}], b: {c: 'z', d: []}}"#).unwrap();
        let copy = doc.try_clone().ok();
        assert_eq!(copy, Some(doc.clone()));
        // A document that is kept holds no room past its members.
        let room = |list: Option<&Json5Value>| match list {
            Some(Json5Value::Array(items)) => Some((items.capacity(), items.len())),
            _ => None,
        };
        let list = copy.as_ref().and_then(|copy| copy.get("a"));
        assert_eq!(room(list), Some((6, 6)));
        assert_eq!(
            doc.try_to_json5_text().ok(),
            Some(doc.to_json5_text()),
            "the same text through the heap sink"
        );
        // A hex number past 64 bits keeps its exact decimal value as JSON.
        assert_eq!(
            parse("[0xffffffffffffffffffffffffffffffff, 0x0]")
                .unwrap()
                .to_json_text(),
            "[340282366920938463463374607431768211455,0]"
        );
    }

    /// The leaf walk hands the leaves `leaf_entries` lists, in its order, below the path it is
    /// given; a root is never a path, and a scalar below a path is the one leaf there. Turned red
    /// by a walk that keeps a sibling's segment in the path, or one that hands the root.
    #[test]
    fn the_leaf_walk_hands_what_leaf_entries_lists() {
        let doc = parse("{a: {b: 1, c: {d: 'x'}}, e: [], f: {}}").unwrap();
        let mut walked = Vec::new();
        doc.try_for_each_leaf::<CapacityFull<()>>("", |path, value| {
            walked.push((String::from(path), value.clone()));
            Ok(())
        })
        .unwrap();
        let listed: Vec<(String, Json5Value)> = doc
            .leaf_entries()
            .into_iter()
            .map(|(path, value)| (path, value.clone()))
            .collect();
        assert_eq!(walked, listed);

        let mut below = Vec::new();
        doc.try_for_each_leaf::<CapacityFull<()>>("root", |path, _| {
            below.push(String::from(path));
            Ok(())
        })
        .unwrap();
        assert_eq!(below, ["root/a/b", "root/a/c/d", "root/e", "root/f"]);

        let scalar = parse("5").unwrap();
        let mut at_root = 0;
        scalar
            .try_for_each_leaf::<CapacityFull<()>>("", |_, _| {
                at_root += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(at_root, 0, "the root is never a path");
        let mut under = Vec::new();
        scalar
            .try_for_each_leaf::<CapacityFull<()>>("mode", |path, _| {
                under.push(String::from(path));
                Ok(())
            })
            .unwrap();
        assert_eq!(under, ["mode"]);
    }

    /// A visit that refuses ends the walk with its own error, and no later leaf is visited.
    #[test]
    fn a_refused_visit_ends_the_leaf_walk() {
        #[derive(Debug, PartialEq)]
        enum Stop {
            Here(String),
            NoRoom,
        }
        impl From<CapacityFull<()>> for Stop {
            fn from(_: CapacityFull<()>) -> Self {
                Stop::NoRoom
            }
        }
        let doc = parse("{a: 1, b: 2, c: 3}").unwrap();
        let mut seen = Vec::new();
        let stopped = doc.try_for_each_leaf("", |path, _| {
            seen.push(String::from(path));
            if path == "b" {
                return Err(Stop::Here(String::from(path)));
            }
            Ok(())
        });
        assert_eq!(stopped, Err(Stop::Here(String::from("b"))));
        assert_eq!(seen, ["a", "b"]);
    }

    #[test]
    fn strict_json_is_a_json5_subset() {
        let v = parse(r#"{"a": 1, "b": [true, false, null], "c": {"d": "x"}}"#).unwrap();
        assert_eq!(v.get("a"), Some(&Json5Value::Number("1".into())));
        assert_eq!(
            v.get("b"),
            Some(&Json5Value::Array(vec![
                Json5Value::Bool(true),
                Json5Value::Bool(false),
                Json5Value::Null
            ]))
        );
        assert_eq!(v.get("c/d"), Some(&Json5Value::String("x".into())));
    }

    #[test]
    fn the_four_json5_affordances_a_zenoh_config_uses() {
        // Bare keys, single quotes, trailing commas, and both comment forms —
        // the reference DEFAULT_CONFIG.json5 uses every one of them.
        let v = parse(
            r#"
            /// a doc comment
            {
              mode: 'peer', // line comment
              /* block
                 comment */
              listen: { endpoints: ["tcp/127.0.0.1:7447",], },
            }
            "#,
        )
        .unwrap();
        assert_eq!(v.get("mode"), Some(&Json5Value::String("peer".into())));
        assert_eq!(
            v.get("listen/endpoints"),
            Some(&Json5Value::Array(vec![Json5Value::String(
                "tcp/127.0.0.1:7447".into()
            )]))
        );
    }

    #[test]
    fn numbers_keep_their_source_text_so_an_integer_is_never_a_float() {
        let v = parse("{a: 65535, b: 18446744073709551615, c: 0x1f, d: -3, e: 1.5e3}").unwrap();
        // The u64 max round-trips exactly; through an f64 it would not.
        assert_eq!(
            v.get("b"),
            Some(&Json5Value::Number("18446744073709551615".into()))
        );
        assert_eq!(number_as_u64("18446744073709551615"), Some(u64::MAX));
        assert_eq!(number_as_u64("65535"), Some(65_535));
        assert_eq!(number_as_u64("0x1f"), Some(31));
        assert_eq!(number_as_u64("-3"), None);
        assert_eq!(number_as_u64("1.5e3"), None);
        assert_eq!(v.get("c"), Some(&Json5Value::Number("0x1f".into())));
        assert_eq!(v.get("d"), Some(&Json5Value::Number("-3".into())));
        assert_eq!(v.get("e"), Some(&Json5Value::Number("1.5e3".into())));
    }

    #[test]
    fn escapes_resolve_including_a_surrogate_pair_and_a_line_continuation() {
        let v = parse("{a: \"x\\ny\\u00e9\\uD83D\\uDE00\\\n z\"}").unwrap();
        assert_eq!(
            v.get("a"),
            Some(&Json5Value::String("x\ny\u{e9}\u{1F600} z".into()))
        );
    }

    #[test]
    fn a_duplicate_key_is_last_wins_and_both_are_still_recorded() {
        let v = parse("{a: 1, a: 2}").unwrap();
        assert_eq!(v.get("a"), Some(&Json5Value::Number("2".into())));
        assert_eq!(obj(&v).len(), 2);
    }

    #[test]
    fn leaf_paths_treats_an_empty_object_as_a_leaf() {
        let v = parse("{a: {b: 1, c: [1,2]}, plugins: {}}").unwrap();
        assert_eq!(v.leaf_paths(), vec!["a/b", "a/c", "plugins"]);
        // ... but the ROOT is not a path, however leaf-like it is. A caller
        // partitioning these against a known-key set would otherwise see `{}`
        // as an unknown key called "".
        assert!(parse("{}").unwrap().leaf_paths().is_empty());
        assert!(parse("5").unwrap().leaf_paths().is_empty());
    }

    #[test]
    fn what_it_refuses_it_refuses_at_an_offset_rather_than_guessing() {
        // Each of these is a shape a silent parser would paper over.
        for (src, at) in [
            ("{a: 1} {b: 2}", 7), // a second document glued on
            ("{a: 1", 5),         // unterminated object
            ("{1a: 2}", 1),       // a key that is not an identifier
            ("{a: 0x}", 4),       // a hex prefix with no digits
            ("{a: -}", 4),        // a sign with no number
            ("{a: 1e}", 4),       // an exponent with no digits
            ("{a: Nan}", 4),      // a word that is no number of JSON5's
            ("{a: \"x\\1\"}", 7), // an octal escape (offset is the escape CHAR)
            ("{a: /* open", 4),   // an unterminated block comment
            ("{a: 1,, b: 2}", 6), // a hole in a member list
        ] {
            let e = parse(src).unwrap_err();
            assert_eq!(e.offset, at, "{src:?} -> {e}");
        }
    }

    #[test]
    fn get_returns_none_rather_than_panicking_on_a_path_through_a_scalar() {
        let v = parse("{a: 1}").unwrap();
        assert_eq!(v.get("a/b"), None);
        assert_eq!(v.get("nope"), None);
        assert_eq!(v.get(""), Some(&v));
    }

    /// The variant a node IS, named by an EXHAUSTIVE match so a variant added
    /// to the enum cannot slip past the coverage assertion below by simply not
    /// being thought of.
    fn variant_of(v: &Json5Value) -> &'static str {
        match v {
            Json5Value::Null => "Null",
            Json5Value::Bool(_) => "Bool",
            Json5Value::Number(_) => "Number",
            Json5Value::String(_) => "String",
            Json5Value::Array(_) => "Array",
            Json5Value::Object(_) => "Object",
        }
    }

    /// Every variant occurring anywhere in `v`, itself included.
    fn variants_reached(v: &Json5Value, out: &mut Vec<&'static str>) {
        out.push(variant_of(v));
        match v {
            Json5Value::Array(items) => items.iter().for_each(|i| variants_reached(i, out)),
            Json5Value::Object(entries) => {
                entries.iter().for_each(|(_, i)| variants_reached(i, out));
            }
            _ => {}
        }
    }

    /// R2303 (open-debt item 636) — [`Json5Value::to_json5_text`] is the
    /// parser's INVERSE, asserted as the round trip rather than against a
    /// transcribed string.
    ///
    /// A transcription would have frozen this author's idea of the output —
    /// where the spaces go, whether a key is quoted — none of which is the
    /// contract. The contract is that the text re-reads as the same value, and
    /// only a re-parse can say so.
    ///
    /// The witness carries EVERY variant, and the test proves that rather than
    /// claiming it: an exhaustive `match` names the variants and the walk
    /// counts the ones the document actually reached, so a variant added to the
    /// enum fails to compile in `variant_of` and a variant merely FORGOTTEN in
    /// the witness fails here. An emitter is a per-variant surface, so a
    /// witness missing one leaves that one entirely ungated — which is how
    /// `null` and an object value came to re-render as the STRINGS `"null"` and
    /// `"{...}"` in this workspace's C config store.
    #[test]
    fn to_json5_text_is_the_parsers_inverse_over_every_variant() {
        let src = r#"{
            nothing: null,
            yes: true,
            no: false,
            int: 65535,
            hex: 0x1f,
            exp: -1.5e3,
            plain: "tcp/127.0.0.1:7447",
            awkward: "a \" b \\ c \n d é",
            empty_list: [],
            mixed: [{kind: "current_exe_parent", value: null}, ".", 7],
            empty_object: {},
            nested: {deep: {deeper: ["x"]}},
        }"#;
        let parsed = parse(src).expect("the witness must parse");

        let mut reached = Vec::new();
        variants_reached(&parsed, &mut reached);
        for variant in ["Null", "Bool", "Number", "String", "Array", "Object"] {
            assert!(
                reached.contains(&variant),
                "the witness reaches no {variant}, so the emitter's {variant} arm is ungated"
            );
        }

        let text = parsed.to_json5_text();
        let reparsed =
            parse(&text).unwrap_or_else(|e| panic!("re-emit does not re-read: {e}\n{text}"));
        assert_eq!(
            reparsed, parsed,
            "the round trip changed the value:\n{text}"
        );

        // And it is STABLE, not merely equal once: a second pass over the
        // emitter's own output must produce the same bytes, which is what a
        // consumer diffing two configs relies on.
        assert_eq!(reparsed.to_json5_text(), text);
    }

    /// A string value is ESCAPED by the emitter, not pasted.
    ///
    /// Separate from the round trip above because a paste-through emitter can
    /// still round-trip: `"a\"b"` emitted raw produces text that fails to parse
    /// — caught there — but a value whose escape merely CHANGES form would not
    /// be. This pins the escaper is the shared one, by its output.
    #[test]
    fn to_json5_text_escapes_a_string_rather_than_pasting_it() {
        let v = Json5Value::String(String::from("a\"b\\c\nd"));
        assert_eq!(v.to_json5_text(), "\"a\\\"b\\\\c\\nd\"");
    }

    /// R2804 — every number spelling this parser admits and JSON does not is
    /// respelled, value unchanged, and one JSON already allows is left alone.
    /// The inputs are PARSED, not constructed, so each is a spelling this
    /// reader really accepts; the JSON5 emitter keeps every one as written.
    #[test]
    fn to_json_text_respells_json5_only_numbers_as_json() {
        for (json5, json) in [
            ("+1", "1"),
            ("0x1f", "31"),
            ("-0X10", "-16"),
            ("-0x0", "0"),
            (".5", "0.5"),
            ("5.", "5.0"),
            ("1.e5", "1.0e5"),
            ("+.5E-3", "0.5E-3"),
            ("0", "0"),
            ("-0", "-0"),
            ("12.25e+2", "12.25e+2"),
            ("Infinity", "null"),
            ("-Infinity", "null"),
            ("+NaN", "null"),
        ] {
            let v = parse(json5).unwrap_or_else(|e| panic!("{json5}: {e}"));
            assert_eq!(v.to_json_text(), json, "{json5}");
            assert_eq!(v.to_json5_text(), json5, "the JSON5 spelling survives");
        }
        // Inside structure too, and nothing but numbers moves.
        let v = parse("{ a: [0x10, 'x', +2], b: null }").unwrap();
        assert_eq!(v.to_json_text(), r#"{"a":[16,"x",2],"b":null}"#);
        // The parser yields no leading zero; a number built by hand may hold one.
        for (number, json) in [("007", "7"), ("-007.50", "-7.50")] {
            let v = Json5Value::Number(String::from(number));
            assert_eq!(v.to_json_text(), json, "{number}");
        }
        // A hex literal no 128-bit integer holds is kept exact, as a string.
        let wide = alloc::format!("0x1{}", "0".repeat(32));
        assert_eq!(
            parse(&wide).unwrap().to_json_text(),
            alloc::format!("\"{wide}\"")
        );
    }

    /// What the grammar of JSON5 holds is read and what it does not hold is refused, by the tree's
    /// reader and by the walk that steps over a value alike, and each document is one `json5` 0.4.1,
    /// the reader of a zenoh node's config, takes or refuses with it; but for the last rows, where
    /// that reader leaves the grammar or this one is read wider than it. Turned red by a form of white
    /// space, a comment's end, a number, a name or an escape missing from the lexer, or by an
    /// octal escape taken.
    #[test]
    fn a_document_is_read_where_json5_holds_it_and_refused_where_not() {
        // What `document` is read as, or `None` where it is refused.
        let read = |document: &str| {
            let tree = parse(document);
            let mut lex = Lexer::new(document);
            let stepped = lex
                .skip_trivia()
                .and_then(|()| lex.skip_value(8))
                .and_then(|()| lex.skip_trivia());
            assert_eq!(
                tree.is_ok(),
                stepped.is_ok() && lex.at_end(),
                "the two walks: {document:?}"
            );
            let value = tree.ok()?.to_upstream_value_json_text();
            Some(value.unwrap_or_else(|refused| refused.to_string()))
        };
        for (document, value) in [
            // Escapes: a character by two hexadecimal digits, the vertical tab, one that names no
            // character but its own, and a line continued past each of its ends.
            (r"'\x70eer'", Some(r#""peer""#)),
            (r"'\xe9\xFF'", Some("\"\u{e9}\u{ff}\"")),
            (r"'\v'", Some(r#""\u000b""#)),
            (r"'\peer\/\a\'\\'", Some(r#""peer/a'\\""#)),
            ("'\\\u{e9}\\\u{20ac}'", Some("\"\u{e9}\u{20ac}\"")),
            (r"'\0'", Some(r#""\u0000""#)),
            ("'a\\\nb\\\rc\\\r\nd'", Some(r#""abcd""#)),
            ("'a\\\u{2028}b\\\u{2029}c'", Some(r#""abc""#)),
            (r"'\x7'", None),
            (r"'\xg0'", None),
            (r"'\1'", None),
            (r"'\9'", None),
            (r"'\u00e'", None),
            // Bare names: escaped, and of letters past ASCII.
            (r"{\u006dode: 1}", Some(r#"{"mode":1}"#)),
            (r"{m\u006fd\u0065: 1}", Some(r#"{"mode":1}"#)),
            ("{\u{e9}t\u{e9}: 1}", Some("{\"\u{e9}t\u{e9}\":1}")),
            ("{a\u{c124}: 1}", Some("{\"a\u{c124}\":1}")),
            ("{\u{e9}\u{a0}: 1}", Some("{\"\u{e9}\":1}")),
            (r"{a\x62: 1}", None),
            (r"{a\u62: 1}", None),
            ("{1\u{e9}: 1}", None),
            ("{a-b: 1}", None),
            // Numbers of no digits, which JSON's own writer has as `null`.
            ("[Infinity, -Infinity, NaN, -NaN]", Some("[null,null,null,null]")),
            ("{a: {b: Infinity}}", Some(r#"{"a":{"b":null}}"#)),
            // A whole part is `0` or begins with another digit; the digits of a fraction, of an
            // exponent and of a hexadecimal number begin with any.
            ("[0, -0, 0.07, .07, 1e07, 0x07]", Some("[0,0,0.07,0.07,10000000.0,7]")),
            ("007", None),
            ("-07", None),
            ("[+00]", None),
            ("{a: 00.5}", None),
            ("01e3", None),
            ("08", None),
            // A string ends on the line it begins in, but past an escaped end of it.
            ("'a\nb'", None),
            ("\"a\rb\"", None),
            ("{'a\r\nb': 1}", None),
            ("'\\n\n'", None),
            ("'a\tb'", Some(r#""a\tb""#)),
            ("Infinit", None),
            ("[nan]", None),
            ("[-Inf]", None),
            // Comments: a line ends at each of its four ends.
            ("// c\r1", Some("1")),
            ("// c\u{2028}1", Some("1")),
            ("// c\u{2029}1", Some("1")),
            ("// \u{e2}\u{2027}\u{202a}\n1", Some("1")),
            ("// c\u{85}1", None),
            // White space, before and after each token.
            (
                "\u{b}{\u{c}a\u{a0}:\u{feff}1\u{2028},\u{2029}b\u{3000}:\u{1680}2\u{2003}}\u{202f}\u{205f}",
                Some(r#"{"a":1,"b":2}"#),
            ),
            ("\u{feff}\u{feff}1", Some("1")),
            ("\u{85}1", None),
            ("\u{200b}1", None),
        ] {
            assert_eq!(read(document).as_deref(), value, "{document:?}");
            let theirs = json5::from_str::<serde_json::Value>(document).ok();
            let theirs = theirs.map(|value| value.to_string());
            assert_eq!(theirs.as_deref(), value, "json5 of {document:?}");
        }
        for (document, value) in [
            // The grammar has no digit after `\0`, which that reader takes.
            (r"'\07'", None),
            // The grammar takes these two into a string unescaped, which that reader refuses.
            ("'a\u{2028}b'", Some("\"a\u{2028}b\"")),
            // A dash is no letter: a bare name is read wider here (`Lexer::member_name`).
            ("{a\u{2014}b: 1}", Some("{\"a\u{2014}b\":1}")),
        ] {
            assert_eq!(read(document).as_deref(), value, "{document:?}");
            assert_eq!(
                json5::from_str::<serde_json::Value>(document).is_ok(),
                value.is_none(),
                "json5 of {document:?}"
            );
        }
    }

    /// §5.23 `adminspace-core` — the upstream-value rendering, graded against
    /// upstream's OWN pipeline rather than against expectations written here:
    /// each document is read by `json5` 0.4.1 into a `serde_json::Value` and
    /// written by `serde_json`, exactly as the pin reads and serves `metadata`.
    ///
    /// The corpus is built to reach every branch the claim has: key sorting,
    /// a duplicate key, each float layout, both signed zeros,
    /// the `i64` / hex split, and each of the three refusals.
    #[test]
    fn the_upstream_value_rendering_is_upstreams_own_bytes() {
        let corpus = [
            // Object keys: sorted by bytes, last duplicate wins, nested too.
            r#"{ zeta: 1, alpha: { y: 2, b: 3 }, "Upper": 4, "é": 5, alpha: { k: 6 } }"#,
            r#"{ name: 'strawberry', location: "Penny Lane", tags: [3, 'b', null, true] }"#,
            // Integers: decimal, signed, extremes, hex (with `e`).
            "[0, -0, +7, 9223372036854775807, -9223372036854775808]",
            "[0x0, 0xE, 0Xff, 0xFFFFFFFF]",
            // Floats, one per layout: 1234e7, 1234e-2, 1234e-6, 1e+30, 1.234e+33.
            "[12340000000.0, 1e3, 1.50, 12.34, .5, 5., 0.001234, 1e-4]",
            "[1e30, 1e-7, 1.234e33, 1.5e-10, 1e16, 1e17, 123456789012345680000.0]",
            // The fixed range's two edges, each side of each edge.
            "[1e15, 9.5e15, 1.5e15, 1e-5, 1.25e-5, 1e-6, 1.25e-6, 1e100, 1e-100]",
            "[0.0, -0.0, -1.5, 2.5e-5, 0.1, 1.7976931348623157e308, 5e-324]",
            // Strings: every escape the writer knows, a control byte, non-ASCII.
            "[\"a\\\"b\\\\c\\nd\\te\\u0001f\\u00e9/\"]",
            // Scalars at the root.
            "null",
            "'x'",
            "42",
        ];
        for doc in corpus {
            let theirs: serde_json::Value = json5::from_str(doc).expect(doc);
            let theirs = serde_json::to_string(&theirs).unwrap();
            let ours = parse(doc).expect(doc).to_upstream_value_json_text();
            assert_eq!(ours.as_deref(), Ok(theirs.as_str()), "document: {doc}");
        }

        // The three literals upstream refuses, refused here too — and a
        // document upstream REFUSES must not be one this rendering serves.
        let refused = [
            (
                "[0x100000000]",
                UpstreamNumberError::HexWiderThanU32("0x100000000".into()),
            ),
            (
                "[9223372036854775808]",
                UpstreamNumberError::NotAnI64("9223372036854775808".into()),
            ),
            ("[-0x1]", UpstreamNumberError::NotAnI64("-0x1".into())),
            (
                "[+Infinity]",
                UpstreamNumberError::NotAnI64("+Infinity".into()),
            ),
            ("[1e400]", UpstreamNumberError::OverflowsF64("1e400".into())),
        ];
        for (doc, error) in refused {
            assert!(
                json5::from_str::<serde_json::Value>(doc).is_err(),
                "the oracle accepts {doc}, so this row is not a refusal"
            );
            assert_eq!(
                parse(doc).expect(doc).to_upstream_value_json_text(),
                Err(error),
                "document: {doc}"
            );
        }
    }
}
