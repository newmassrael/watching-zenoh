// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `narrow-vle`: every narrow VLE read in wz-owned Rust is adjudicated against the upstream codec
//! that decides whether it refuses or truncates.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! narrow_vle_read_census`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. Each row of [`ADJUDICATED`]
//! carries, beside its verdict, the reason the upstream codec decides it so: a row is reasoned
//! about there.
//!
//! # The rule
//!
//! Every narrow VLE read in wz-owned Rust (a zint field whose value type is narrower than `u64`) is
//! adjudicated against the upstream codec that decides whether it refuses a value that does not fit
//! or truncates it. The census is of the set, not a count: each read is keyed and must carry its
//! verdict in `ADJUDICATED`, and a read with no row, or a row with no read, is a finding.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's files under `crates/` and `out/` that git's pathspec
//!    `<tree>/**/*.rs` selects. The corpus also holds an untracked file git does not ignore, which
//!    `git ls-files` leaves out; the two agree on any tree whose sources are committed or staged.
//! 2. A file is read as UTF-8 with an invalid sequence replaced, where `read_text` raises; the
//!    script fails with a traceback on such a file and this reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The trees whose Rust wz owns the reader choice in.
pub const TREES: [&str; 2] = ["crates", "out"];

/// The file a finding tells the reader to edit.
const SCRIPT: &str = "tools/wz-verify/wz-verify/src/gates/narrow_vle_read_census.rs";

/// Site key (`<path>::<enclosing fn>::<field>`) -> what upstream does there, and why.
pub const ADJUDICATED: &[(&str, &str, &str)] = &[
    (
        "crates/wz-session-core/src/dissect.rs::vle_u16::",
        "REFUSE",
        "the PRIMITIVE, not a field: `SpanCursor::vle_u16` is the refusing reader itself, called for a key expression's scope (`walk_wireexpr` below), the field upstream reads bounded (`commons/zenoh-codec/src/core/wire_expr.rs` @ `let zodec = Zenoh080Bounded::<ExprId>::new();`).",
    ),
    // A key expression's scope and a request's id. Upstream reads both bounded
    // (`commons/zenoh-codec/src/core/wire_expr.rs` @
    // `let zodec = Zenoh080Bounded::<ExprId>::new();`, and
    // `commons/zenoh-codec/src/network/request.rs` @
    // `let id: RequestId = bodec.read(&mut *reader)?;` with the response and
    // response-final readers alike), so a value past `ExprId` / `RequestId` is
    // `DidntRead` there, and the narrow reads below are the faithful ones.
    (
        "crates/wz-session-core/src/dissect.rs::walk_wireexpr::id",
        "REFUSE",
        "a key expression's scope, `Zenoh080Bounded::<ExprId>` upstream: a varint past u16 is `DidntRead` there, so the walk halts where upstream stops reading the batch.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_request::rid",
        "REFUSE",
        "a Request's id, `Zenoh080Bounded::<RequestId>` upstream (u32).",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_response::request_id",
        "REFUSE",
        "a Response's request id, `Zenoh080Bounded::<RequestId>` upstream.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_response_final::request_id",
        "REFUSE",
        "a ResponseFinal's request id, `Zenoh080Bounded::<RequestId>` upstream.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::head_keyexpr::rid",
        "REFUSE",
        "the same request id `walk_request` / `walk_response` read, skipped to reach the key expression; refused at the same width.",
    ),
    (
        "out/wz-codecs/wireexpr_local.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_wireexpr`'s `id`: the scope is `Zenoh080Bounded::<ExprId>` upstream.",
    ),
    (
        "out/wz-codecs/wireexpr_nonlocal.rs::read_into::",
        "REFUSE",
        "as `wireexpr_local.rs`: the other mapping arm of the same scope.",
    ),
    (
        "out/wz-codecs/request.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_request`'s `rid`: `Zenoh080Bounded::<RequestId>` upstream.",
    ),
    (
        "out/wz-codecs/request.rs::read_into_with::",
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives the decode.",
    ),
    (
        "out/wz-codecs/response.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_response`'s `request_id`.",
    ),
    (
        "out/wz-codecs/response.rs::read_into_with::",
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives the decode.",
    ),
    (
        "out/wz-codecs/response_final.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_response_final`'s `request_id`.",
    ),
    (
        "out/wz-codecs/response_final.rs::read_with::",
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives the decode.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::vle_u32::",
        "REFUSE",
        "the PRIMITIVE, as above -- `SpanCursor::vle_u32`.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_encoding::packed_id",
        "REFUSE",
        "`Encoding.id` is written AND read through `Zenoh080Bounded::<u32>` (zenoh-codec/src/core/encoding.rs:47 and :64-65), so upstream itself answers `DidntRead` on a value past u32. The narrow read is right here, and this row is the CONTROL that keeps the gate from reading as \"every narrow read is a bug\".",
    ),
    // The generated rows below read in `decode_into`. Since the SCE pin 07cb8c5020
    // (the one-pass lent decode, R4249) a codec reads the frame once there, into
    // whatever the profile stores, and `store_into` reads nothing of its own; the
    // `store_into` rows the two-pass decode needed left with it (R4253). Since the codec tree
    // was regenerated with cold entry points the read is in `read_into`, and in `read_with`
    // where a chain hook drives it; `decode_into` reads nothing of its own.
    (
        "out/wz-codecs/encoding.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_encoding` above, and correct for the same reason: upstream's `Encoding` codec is `Zenoh080Bounded::<u32>` on both sides.",
    ),
    // The sliced Put payload (item 852 follow-on, R3009). Read at the pinned
    // upstream: `Zenoh080Sliced::<u32>` holds a `Zenoh080Bounded::<u32>` and
    // reads BOTH the slice count (`let num: usize = self.codec.read(..)`) and
    // each kind (`let kind: u8 = self.codec.read(..)`) through it
    // (`commons/zenoh-codec/src/core/zbuf.rs` @
    // `impl<R> RCodec<ZBuf, &mut R> for Zenoh080Sliced<$bound>`), and
    // `Zenoh080Bounded<u32>` answers `DidntRead` on a varint past u32
    // (`commons/zenoh-codec/src/core/zint.rs` @
    // `macro_rules! zint_impl_codec {`). The kind is then narrowed to its low byte by the
    // `as` in that macro, which the host does with `put_payload::slice_kind`;
    // the REFUSAL, which is what this census asks about, is at 32 bits.
    (
        "crates/wz-session-core/src/dissect.rs::walk_msg_put::slice_count",
        "REFUSE",
        "the slice count, read at `Zenoh080Bounded::<u32>` upstream (`commons/zenoh-codec/src/core/zbuf.rs` @ `let num: usize = self.codec.read(&mut *reader)?;`): a varint past u32 is `DidntRead` there too.",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_zbuf_slice::kind",
        "REFUSE",
        "a slice's kind, read at `Zenoh080Bounded::<u32>` upstream (`commons/zenoh-codec/src/core/zbuf.rs` @ `let kind: u8 = self.codec.read(&mut *reader)?;`): a varint past u32 is refused there, and only then is the value cut to a byte.",
    ),
    (
        "out/wz-codecs/msg_put.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_msg_put`'s `slice_count`, correct for the same reason: the count is `Zenoh080Bounded::<u32>` upstream.",
    ),
    (
        "out/wz-codecs/msg_put.rs::read_into_with::",
        "REFUSE",
        "the same field as `read_into` above, read where a chain hook drives the decode.",
    ),
    (
        "out/wz-codecs/zbuf_slice.rs::read_into::",
        "REFUSE",
        "the generated sibling of `walk_zbuf_slice`'s `kind`, correct for the same reason: the kind is `Zenoh080Bounded::<u32>` upstream.",
    ),
    // The sliced Query value (R3045). The value of a Query that follows the
    // shared-memory marker is read by the same `Zenoh080Sliced::<u32>` the Put's
    // payload is (`commons/zenoh-codec/src/zenoh/mod.rs` @
    // `let codec = Zenoh080Sliced::<u32>::new(true);`), so its slice count is the
    // same `Zenoh080Bounded::<u32>` read as the Put's, above.
    (
        "crates/wz-session-core/src/dissect.rs::walk_query_sliced_value::slice_count",
        "REFUSE",
        "the dissector's walk of the same slice count (R3046), read at `Zenoh080Bounded::<u32>` upstream as `walk_msg_put`'s is: a varint past u32 is `DidntRead` there too.",
    ),
    (
        "out/wz-codecs/query_value_zbuf.rs::read_into::",
        "REFUSE",
        "the Query value's slice count, the sibling of `msg_put.rs`'s above: `ValueType`'s reader hands its payload to `Zenoh080Sliced::<u32>`, whose count is `Zenoh080Bounded::<u32>`, so a varint past u32 is `DidntRead` upstream too.",
    ),
    (
        "out/wz-codecs/query_value_zbuf.rs::read::",
        "REFUSE",
        "the same field as `read_into` above, in the one body every read of the view runs: `read_with` hands its hook's read to it (SCE ADR 0195).",
    ),
    (
        "crates/wz-session-core/src/network_message.rs::answered_by::",
        "REFUSE",
        "a Response's request id read ahead of its record to say which get it answers, `Zenoh080Bounded::<RequestId>` upstream (`commons/zenoh-codec/src/network/response.rs` @ `let rid: RequestId = bodec.read(&mut *reader)?;`): a varint past u32 answers no get here, and the record's own read then refuses it as `walk_response`'s does.",
    ),
    // The extension admission's readers (`ext_admit.rs`): each reads a field of a
    // declared extension's body to judge that the body holds it, as upstream's codec reads it.
    (
        "crates/wz-session-core/src/ext_admit.rs::read_wire_expr::",
        "REFUSE",
        "an undeclaration's scope, `Zenoh080Bounded::<ExprId>` upstream, as `walk_wireexpr`'s (`commons/zenoh-codec/src/core/wire_expr.rs` @ `let scope: ExprId = zodec.read(&mut *reader)?;`).",
    ),
    (
        "out/wz-codecs/wire_expr_ext_body.rs::read_into::",
        "TRUNCATE",
        "an undeclaration's wire expression extension scope, read by upstream's `Zenoh080Header` through its plain `Zenoh080` as an `ExprLen` (`commons/zenoh-codec/src/network/declare.rs` @ `let scope: ExprLen = self.codec.read(&mut zeader)?;`), whose u16 read is `x as u16`: upstream cuts a varint past u16 where this read refuses it, a divergence open as a debt, not a faithful read.",
    ),
    (
        "crates/wz-session-core/src/ext_admit.rs::read_encoding::",
        "REFUSE",
        "a Query value's encoding id, `Zenoh080Bounded::<u32>` upstream on both sides, as `walk_encoding`'s `packed_id` above.",
    ),
];

/// Readers kept on purpose with nothing calling them: key -> why.
pub const KEPT_WITHOUT_CALLER: &[(&str, &str)] = &[];

/// What the name of every cursor reader holds.
const READER: &str = "vle_u";

/// A cursor reader's declaration, where a width enters this tree.
static WIDTH_DECL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bfn\s+(?:read_)?vle_u(\d+)\s*\(", pyre::NONE));
static ARG: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\(\s*"([^"]+)""#, pyre::NONE));
static FN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|async\s+|unsafe\s+)*fn\s+([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});
/// The function each line of `src` lies in, one name per line, "" outside every function: the
/// script's `enclosing_fns`, whose docstring says why it reads brace depth.
///
/// The text is read with its comments and literal bodies blanked (`wz_corpus::strip`), which
/// keeps every line where it was, so the names line up with `py::splitlines(src)`.
pub fn enclosing_fns(src: &str) -> Vec<String> {
    let stripped = wz_corpus::strip(src, Literals::Blank);
    let mut out = Vec::new();
    // (function, brace depth its body opened at)
    let mut stack: Vec<(String, i64)> = Vec::new();
    // (function, nesting its signature began at)
    let mut pending: Option<(String, i64)> = None;
    let (mut depth, mut nest, mut angle) = (0i64, 0i64, 0i64);
    for line in py::splitlines(&stripped) {
        let top = stack
            .last()
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let mut opened = String::new();
        if let Some(m) = FN.match_(line) {
            pending = Some((m.g(1).to_string(), nest));
            angle = 0;
        }
        let header = pending
            .as_ref()
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let mut prev = '\0';
        for ch in line.chars() {
            let at_level = pending.as_ref().is_some_and(|(_, at)| nest == *at) && angle <= 0;
            match ch {
                '(' | '[' => nest += 1,
                ')' | ']' => nest -= 1,
                '<' if pending.is_some() => angle += 1,
                '>' if pending.is_some() && prev != '-' => angle -= 1,
                '{' => {
                    depth += 1;
                    if at_level {
                        if let Some((name, _)) = pending.take() {
                            opened = name.clone();
                            stack.push((name, depth));
                        }
                    }
                }
                '}' => {
                    if stack.last().is_some_and(|(_, at)| *at == depth) {
                        stack.pop();
                    }
                    depth -= 1;
                }
                ';' if at_level => pending = None,
                _ => {}
            }
            prev = ch;
        }
        out.push(if !opened.is_empty() {
            opened
        } else if !header.is_empty() {
            header
        } else {
            top
        });
    }
    out
}

/// A call, with the reader's whole name captured.
static CALLER: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\b(?:self\.cur\.|cursor\.|c\.)?((?:read_)?vle_u\d+)\(",
        pyre::NONE,
    )
});

/// `int(w)` of a width's digits.
fn width(w: &str) -> u64 {
    w.parse().unwrap_or(u64::MAX)
}

/// Every width `src` declares a narrow reader for, widest last.
pub fn narrow_widths(src: &str) -> Vec<String> {
    let found: BTreeSet<String> = WIDTH_DECL
        .findall(src)
        .into_iter()
        .filter(|w| width(w) < 64)
        .collect();
    let mut found: Vec<String> = found.into_iter().collect();
    found.sort_by_key(|w| width(w));
    found
}

/// The message the script exits with when no narrow reader is declared.
const NO_WIDTHS: &str = "narrow-vle: no narrow VLE reader is declared anywhere in the censused \
                         trees -- the derivation is dead and this census would report OK without \
                         having looked";

/// The read pattern for `widths`, or the script's hard failure.
fn call_pattern(widths: &[String]) -> Result<Re, String> {
    if widths.is_empty() {
        return Err(NO_WIDTHS.to_string());
    }
    let alt = widths.join("|");
    Ok(Re::new(
        &format!(r"\b(?:self\.cur\.|cursor\.|c\.)?(read_vle_u(?:{alt})|vle_u(?:{alt}))\("),
        pyre::NONE,
    ))
}

/// Site key -> `<path>:<line>`, over one source's text.
pub fn census_text(
    rel: &str,
    src: &str,
    widths: &[String],
) -> Result<BTreeMap<String, String>, String> {
    let call_re = call_pattern(widths)?;
    Ok(calls_in(rel, src, &call_re))
}

/// [`census_text`] by the pattern of the widths' calls.
fn calls_in(rel: &str, src: &str, call_re: &Re) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    // Every call names a reader.
    if !src.contains(READER) {
        return found;
    }
    let lines = py::splitlines(src);
    for (lineno, (line, enclosing)) in lines.into_iter().zip(enclosing_fns(src)).enumerate() {
        if py::lstrip(line).starts_with("//") {
            continue;
        }
        let Some(call) = call_re.search(line) else {
            continue;
        };
        // `ARG.search(line, call.end() - 1)`: the pattern has no anchor and no lookbehind, so a
        // search of the rest of the line from that byte is the same search.
        let from = call.end() - 1;
        let field = ARG.search(&line[from..]).map_or("", |arg| arg.g(1));
        found
            .entry(format!("{rel}::{enclosing}::{field}"))
            .or_insert_with(|| format!("{rel}:{}", lineno + 1));
    }
    found
}

/// Site key -> `<path>:<line>` for every narrow VLE read of `sources`, the widths pooled over all
/// of them.
pub fn census(sources: &[(String, &str)]) -> Result<BTreeMap<String, String>, String> {
    let mut widths: BTreeSet<String> = BTreeSet::new();
    for (_, src) in sources {
        widths.extend(narrow_widths(src));
    }
    let mut widths: Vec<String> = widths.into_iter().collect();
    widths.sort_by_key(|w| width(w));
    let call_re = call_pattern(&widths)?;
    let mut found = BTreeMap::new();
    for (rel, src) in sources {
        found.extend(calls_in(rel, src, &call_re));
    }
    Ok(found)
}

/// `<path>:<line>` of every call to `name` that is not inside its own body.
pub fn callers_outside(name: &str, sources: &[(String, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, src) in sources.iter().filter(|(_, src)| src.contains(name)) {
        let lines = py::splitlines(src);
        for (lineno, (line, enclosing)) in lines.into_iter().zip(enclosing_fns(src)).enumerate() {
            if py::lstrip(line).starts_with("//") || enclosing == name {
                continue;
            }
            for hit in CALLER.finditer(line) {
                if hit.g(1) == name {
                    out.push(format!("{rel}:{}", lineno + 1));
                }
            }
        }
    }
    out
}

/// Whether git's pathspec `<tree>/**/*.rs` selects `path`: without `:(glob)` a `*` matches a
/// slash too, so it is the tree's prefix, a slash somewhere after it and `.rs` at the end.
fn censused(path: &str) -> bool {
    TREES.iter().any(|tree| {
        path.strip_prefix(tree)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.strip_suffix(".rs"))
            .is_some_and(|stem| stem.contains('/'))
    })
}

/// The run over the tree: what it prints and its exit code.
fn run(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(format!("  narrow-vle FAIL: {e}")),
    };
    let paths: Vec<&String> = corpus
        .entries_in(&TREES.map(|tree| format!("{tree}/**/*.rs")))
        .filter(|(path, entry)| entry.is_blob() && censused(path))
        .map(|(path, _)| path)
        .collect();
    if paths.is_empty() {
        return Report::refused(format!(
            "  narrow-vle FAIL: no tracked Rust under {}",
            TREES.join(", ")
        ));
    }
    let mut sources: Vec<(String, &str)> = Vec::new();
    for path in paths {
        match corpus.text(path) {
            Ok(Some(text)) => sources.push((path.clone(), text)),
            Ok(None) => {}
            Err(e) => return Report::refused(format!("  narrow-vle FAIL: {e}")),
        }
    }
    let found = match census(&sources) {
        Ok(found) => found,
        Err(message) => return Report::refused(message),
    };
    let adjudicated: BTreeMap<&str, &str> = ADJUDICATED
        .iter()
        .map(|&(key, verdict, _)| (key, verdict))
        .collect();
    let mut report = Report::default();
    let mut failed = false;
    for (key, at) in &found {
        if adjudicated.contains_key(key.as_str()) {
            continue;
        }
        failed = true;
        report.out(format!(
            "  narrow-vle FAIL: {at} reads a zint into a narrow type and nothing says whether \
             upstream refuses or truncates there.\n    Read the field's upstream codec: \
             `Zenoh080Bounded<uN>` means the narrow read is right, plain `Zenoh080` means it \
             truncates and a narrow read stops a batch walk on a message the network delivers. \
             Then add `{key}` to ADJUDICATED in {SCRIPT}, with the reason."
        ));
    }
    for key in adjudicated.keys() {
        if found.contains_key(*key) {
            continue;
        }
        failed = true;
        if let Some((_, why)) = KEPT_WITHOUT_CALLER.iter().find(|(k, _)| k == key) {
            report.out(format!(
                "  narrow-vle FAIL: `{key}` is gone, and it was KEPT ON PURPOSE with nothing \
                 calling it:\n    {why}\n    If that reasoning no longer holds, say so and remove \
                 BOTH this row and its KEPT_WITHOUT_CALLER entry. If it was removed for having no \
                 caller, that is the thing the entry is about."
            ));
            continue;
        }
        report.out(format!(
            "  narrow-vle FAIL: ADJUDICATED names `{key}`, which no longer exists. An adjudication \
             that outlives its code is the shape open-debt item 47 is about — delete the row in \
             the commit that removed the read."
        ));
    }
    let mut kept: Vec<(&str, &str)> = KEPT_WITHOUT_CALLER.to_vec();
    kept.sort();
    for (key, why) in kept {
        if !adjudicated.contains_key(key) {
            failed = true;
            report.out(format!(
                "  narrow-vle FAIL: `{key}` is kept without a caller and is not adjudicated -- a \
                 reader nothing calls still has to say what upstream does at its width"
            ));
        }
        // `key.rsplit("::", 2)[1]`: the enclosing function of a `<path>::<fn>::<field>` key.
        let mut parts: Vec<&str> = key.rsplitn(3, "::").collect();
        parts.reverse();
        let reader = parts.get(1).copied().unwrap_or(parts[0]);
        let callers = callers_outside(reader, &sources);
        if !callers.is_empty() {
            failed = true;
            let first: Vec<&str> = callers.iter().take(3).map(String::as_str).collect();
            report.out(format!(
                "  narrow-vle FAIL: `{reader}` is declared as kept WITHOUT a caller, and it now has \
                 {}: {}. The reason recorded for keeping it was: {why}\n    Delete the \
                 KEPT_WITHOUT_CALLER entry -- the field it was waiting for has arrived, which is \
                 the entry being answered rather than the entry being wrong.",
                callers.len(),
                first.join(", ")
            ));
        }
    }
    if failed {
        report.code = 1;
        return report;
    }
    let mismatches = ADJUDICATED
        .iter()
        .filter(|(_, verdict, _)| *verdict == "MISMATCH")
        .count();
    report.out(format!(
        "  narrow-vle: {} narrow zint read(s), every one adjudicated against its upstream codec \
         ({mismatches} carried as MISMATCH)",
        found.len()
    ));
    report
}

/// The readers this tree declares, as `dissect.rs` declares them: pooled into every case.
const DECLS: &str = concat!(
    "    pub fn vle_u64(&mut self, name: &'static str) {}\n",
    "    pub fn vle_u16(&mut self, name: &'static str) {}\n",
    "    pub fn vle_u16_truncated(&mut self, name: &'static str) {}\n",
    "    pub fn vle_u32(&mut self, name: &'static str) {}\n",
);

/// The detector cases: what each shows, the fixture, and the keys it must yield.
const CASES: &[(&str, &str, &[&str])] = &[
    (
        "an ordinary narrow read is SEEN",
        "fn walk_encoding(c: &mut C) {\n    c.vle_u32(\"packed_id\")?;\n}\n",
        &["fx.rs::walk_encoding::packed_id"],
    ),
    (
        "the `read_` spelling is seen too",
        "fn walk_x(c: &mut C) {\n    self.cur.read_vle_u16(\"id\")?;\n}\n",
        &["fx.rs::walk_x::id"],
    ),
    (
        "a TRUNCATING reader is NOT a narrow read -- it cannot answer `VleWidthOverflow`, so \
         claiming it would put a row in this census that has no upstream question to adjudicate",
        "fn walk_y(c: &mut C) {\n    c.vle_u16_truncated(\"weight\")?;\n}\n",
        &[],
    ),
    (
        "prose about a reader is not a read",
        "fn walk_z(c: &mut C) {\n    // c.vle_u32(\"nope\")\n}\n",
        &[],
    ),
    (
        "A WIDTH THIS TREE GAINS LATER IS SEEN. The pattern used to spell its widths by hand, so \
         a reader at any other width was invisible and this gate stayed green over it -- item \
         327's shape, one census across",
        "fn vle_u24(&mut self, name: &str) {}\nfn walk_w(c: &mut C) {\n    c.vle_u24(\"hop\")?;\n}\n",
        &["fx.rs::vle_u24::", "fx.rs::walk_w::hop"],
    ),
    (
        "a function declared INSIDE another one ends where its body does: the read after a local \
         `fn judge` is the outer function's, as the generated readers lay it out",
        concat!(
            "fn read_with(cursor: &mut C) -> Self {\n",
            "    impl Judge for Noted {\n",
            "        fn judge(&mut self) {\n",
            "            self.n.note();\n",
            "        }\n",
            "    }\n",
            "    let n = cursor.read_vle_u32();\n",
            "    Self { n }\n",
            "}\n",
        ),
        &["fx.rs::read_with::"],
    ),
    (
        "a brace in a literal or a comment moves no scope",
        concat!(
            "fn walk_v(c: &mut C) {\n",
            "    let s = format!(\"}}\");\n",
            "    let t = '}'; // }\n",
            "    c.vle_u16(\"depth\")?;\n",
            "}\n",
        ),
        &["fx.rs::walk_v::depth"],
    ),
    (
        "a const generic in the signature is not the body",
        concat!(
            "fn walk_g(c: &mut C) -> Bounded<u8, { usize::MAX }> {\n",
            "    c.vle_u32(\"len\")?;\n",
            "}\n",
        ),
        &["fx.rs::walk_g::len"],
    ),
];

/// Python's `repr` of a sorted list of keys.
fn sorted_repr(keys: &BTreeSet<String>) -> String {
    crate::text::py_str_list(&keys.iter().collect::<Vec<_>>())
}

/// The failure lines of the cases that do not hold.
fn case_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (name, src, want) in CASES {
        let widths = narrow_widths(&format!("{DECLS}{src}"));
        let got: BTreeSet<String> = match census_text("fx.rs", src, &widths) {
            Ok(found) => found.into_keys().collect(),
            Err(message) => {
                failures.push(message);
                continue;
            }
        };
        let want: BTreeSet<String> = want.iter().map(|k| k.to_string()).collect();
        if got != want {
            failures.push(format!(
                "  narrow-vle SELFTEST FAIL: {name}\n    want {}\n    got  {}",
                sorted_repr(&want),
                sorted_repr(&got)
            ));
        }
    }
    failures
}

/// The gate.
pub struct NarrowVleReadCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &NarrowVleReadCensus;

impl Gate for NarrowVleReadCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify narrow_vle_read_census")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    /// The script takes no argument for its census.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        run(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = case_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(format!(
                "  narrow-vle selftest: {} detector case(s) hold",
                CASES.len()
            ));
        } else {
            report.code = 1;
            for line in failures {
                report.out(line);
            }
        }
        report
    }

    /// `--selftest` anywhere in the argv runs the selftest; any other argv runs the census.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|arg| arg == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        callers_outside, case_failures, census, census_text, censused, enclosing_fns,
        narrow_widths, ADJUDICATED, CASES, DECLS,
    };
    use std::collections::BTreeSet;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "narrow_vle_read_census");
    }

    fn keys(src: &str) -> BTreeSet<String> {
        let widths = narrow_widths(&format!("{DECLS}{src}"));
        census_text("fx.rs", src, &widths)
            .unwrap()
            .into_keys()
            .collect()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn narrow_vle_read_census_selftest_holds() {
        assert_eq!(case_failures(), Vec::<String>::new());
        assert_eq!(CASES.len(), 8);
    }

    #[test]
    fn narrow_vle_read_census_reads_past_a_local_fn_to_the_outer_one() {
        assert_eq!(keys(CASES[5].1), set(&["fx.rs::read_with::"]));
        assert_eq!(
            enclosing_fns(CASES[5].1),
            [
                "read_with",
                "read_with",
                "judge",
                "judge",
                "judge",
                "read_with",
                "read_with",
                "read_with",
                "read_with"
            ]
        );
    }

    #[test]
    fn narrow_vle_read_census_reads_no_scope_off_a_literal_or_a_signature() {
        assert_eq!(keys(CASES[6].1), set(&["fx.rs::walk_v::depth"]));
        assert_eq!(keys(CASES[7].1), set(&["fx.rs::walk_g::len"]));
    }

    #[test]
    fn narrow_vle_read_census_sees_an_ordinary_narrow_read() {
        assert_eq!(keys(CASES[0].1), set(&["fx.rs::walk_encoding::packed_id"]));
    }

    #[test]
    fn narrow_vle_read_census_sees_the_read_spelling() {
        assert_eq!(keys(CASES[1].1), set(&["fx.rs::walk_x::id"]));
    }

    #[test]
    fn narrow_vle_read_census_does_not_count_a_truncating_reader() {
        assert!(keys(CASES[2].1).is_empty());
    }

    #[test]
    fn narrow_vle_read_census_does_not_count_prose() {
        assert!(keys(CASES[3].1).is_empty());
    }

    #[test]
    fn narrow_vle_read_census_sees_a_width_gained_later() {
        assert_eq!(
            keys(CASES[4].1),
            set(&["fx.rs::vle_u24::", "fx.rs::walk_w::hop"])
        );
    }

    #[test]
    fn narrow_vle_read_census_derives_its_widths_and_refuses_none() {
        assert_eq!(narrow_widths(DECLS), ["16", "32"]);
        assert!(census_text("fx.rs", "fn f() {}\n", &[]).is_err());
        let sources = vec![
            ("a.rs".to_string(), "fn vle_u8(&mut self) {}\n"),
            (
                "b.rs".to_string(),
                "fn g(c: &mut C) {\n    c.vle_u8(\"x\")?;\n}\n",
            ),
        ];
        let found = census(&sources).unwrap();
        assert_eq!(found["b.rs::g::x"], concat!("b.rs", ":2"));
        assert_eq!(found["a.rs::vle_u8::"], concat!("a.rs", ":1"));
    }

    #[test]
    fn narrow_vle_read_census_finds_a_caller_outside_the_readers_body() {
        let src = "fn vle_u16(&mut self) {\n    self.cur.read_vle_u16(\"x\")\n}\nfn f() {\n    c.vle_u16(\"y\");\n}\n";
        let sources = vec![("a.rs".to_string(), src)];
        assert_eq!(
            callers_outside("vle_u16", &sources),
            [concat!("a.rs", ":5")]
        );
        assert_eq!(
            callers_outside("read_vle_u16", &sources),
            [concat!("a.rs", ":2")]
        );
    }

    #[test]
    fn narrow_vle_read_census_selects_the_files_git_s_pathspec_does() {
        assert!(censused("crates/a/src/lib.rs"));
        assert!(censused("out/wz-codecs/request.rs"));
        assert!(!censused("out/request.rs"));
        assert!(!censused("crates/a/src/lib.rsx"));
        assert!(!censused("vendor/sce/src/lib.rs"));
    }

    #[test]
    fn narrow_vle_read_census_adjudicates_each_site_once() {
        let keys: BTreeSet<&str> = ADJUDICATED.iter().map(|(k, _, _)| *k).collect();
        assert_eq!(keys.len(), ADJUDICATED.len());
        assert_eq!(ADJUDICATED.len(), 29);
        let unreasoned: Vec<&str> = ADJUDICATED
            .iter()
            .filter(|(_, _, why)| why.trim().is_empty())
            .map(|(k, _, _)| *k)
            .collect();
        assert!(unreasoned.is_empty(), "rows with no reason: {unreasoned:?}");
    }
}
