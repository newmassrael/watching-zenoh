// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `narrow-vle`: every narrow VLE read in wz-owned Rust is adjudicated against the upstream codec
//! that decides whether it refuses or truncates.
//!
//! The port of `scripts/lib/narrow_vle_read_census.py`, whose docstring states the class, why it
//! is a census of the set and not a count, and what it does not decide. [`ADJUDICATED`] holds the
//! script's keys and verdicts; the reason of each row is the script's, and the script is where a
//! row is reasoned about.
//!
//! Deliberate differences:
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

use crate::gate::{Context, Gate, Report};

/// The trees whose Rust wz owns the reader choice in.
pub const TREES: [&str; 2] = ["crates", "out"];

/// The script's file name, which a finding tells the reader to edit.
const SCRIPT: &str = "narrow_vle_read_census.py";

/// Site key (`<path>::<enclosing fn>::<field>`) -> what upstream does there.
pub const ADJUDICATED: &[(&str, &str)] = &[
    ("crates/wz-session-core/src/dissect.rs::vle_u16::", "REFUSE"),
    (
        "crates/wz-session-core/src/dissect.rs::walk_wireexpr::id",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_request::rid",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_response::request_id",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_response_final::request_id",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::head_keyexpr::rid",
        "REFUSE",
    ),
    ("out/wz-codecs/wireexpr_local.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/wireexpr_nonlocal.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/request.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/request.rs::read_with::", "REFUSE"),
    ("out/wz-codecs/response.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/response.rs::read_with::", "REFUSE"),
    ("out/wz-codecs/response_final.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/response_final.rs::read_with::", "REFUSE"),
    ("crates/wz-session-core/src/dissect.rs::vle_u32::", "REFUSE"),
    (
        "crates/wz-session-core/src/dissect.rs::walk_encoding::packed_id",
        "REFUSE",
    ),
    ("out/wz-codecs/encoding.rs::read_into::", "REFUSE"),
    (
        "crates/wz-session-core/src/dissect.rs::walk_msg_put::slice_count",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/dissect.rs::walk_zbuf_slice::kind",
        "REFUSE",
    ),
    ("out/wz-codecs/msg_put.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/msg_put.rs::read_with::", "REFUSE"),
    ("out/wz-codecs/zbuf_slice.rs::read_into::", "REFUSE"),
    (
        "crates/wz-session-core/src/dissect.rs::walk_query_sliced_value::slice_count",
        "REFUSE",
    ),
    ("out/wz-codecs/query_value_zbuf.rs::read_into::", "REFUSE"),
    ("out/wz-codecs/query_value_zbuf.rs::read_with::", "REFUSE"),
    (
        "crates/wz-session-core/src/ext_admit.rs::read_wire_expr::",
        "REFUSE",
    ),
    (
        "crates/wz-session-core/src/ext_admit.rs::read_encoding::",
        "REFUSE",
    ),
];

/// Readers kept on purpose with nothing calling them: key -> why. Empty in the script.
pub const KEPT_WITHOUT_CALLER: &[(&str, &str)] = &[];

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
    let mut found = BTreeMap::new();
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
    Ok(found)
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
    let mut found = BTreeMap::new();
    for (rel, src) in sources {
        found.extend(census_text(rel, src, &widths)?);
    }
    Ok(found)
}

/// `<path>:<line>` of every call to `name` that is not inside its own body.
pub fn callers_outside(name: &str, sources: &[(String, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, src) in sources {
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
        .entries()
        .iter()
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
    let adjudicated: BTreeMap<&str, &str> = ADJUDICATED.iter().copied().collect();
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
             Then add `{key}` to ADJUDICATED in {SCRIPT}."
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
        .filter(|(_, verdict)| *verdict == "MISMATCH")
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
    fn python(&self) -> &'static str {
        "scripts/lib/narrow_vle_read_census.py"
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
        let keys: BTreeSet<&str> = ADJUDICATED.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.len(), ADJUDICATED.len());
        assert_eq!(ADJUDICATED.len(), 27);
    }
}
