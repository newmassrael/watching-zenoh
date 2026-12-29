// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `crossimpl_corpus`: the cross-implementation proof corpus, one predicate for two consumers.
//!
//! `scripts/run-ci.sh` runs this gate as `scripts/wz-verify.sh crossimpl_corpus`, in place of its
//! script. The script stays for the modules that import it (`binary_freshness_lint`,
//! `crossimpl_audit`, `test_discipline_gate`), until they are ported.
//!
//! The port of `scripts/lib/crossimpl_corpus.py`, whose docstring states the two questions
//! (does a test spawn an external binary; does it witness a foreign implementation), why they
//! are answered through the call graph and not a grep, and the proof classes. The script is a
//! module other gates import and a command-line tool with listing modes and a selftest; this is
//! the tool. Run with no argument it scans the corpus and prints nothing.
//!
//! Differences:
//! 1. Every file is the corpus's (tracked, and untracked but not ignored), where the script
//!    reads the disk; the selftest's fixtures are corpora in memory, where the script writes
//!    them to a temporary directory, and a sibling module's path is the corpus's path, where the
//!    script resolves it to an absolute one.
//! 2. A parse that resolves no harness helper, a missing harness library, and an import of a
//!    sibling module no file answers are refused with the script's message alone on stderr
//!    (exit 1), where the script raises and Python prints its traceback before the message.
//! 3. A test carries only what the listing modes and the selftest read: its claims, its line,
//!    its `#[ignore]` and reason, its classes and whether it spawns. The module's other
//!    records (a `none` declaration, a malformed claim line, a claim attached to no test,
//!    `helper_idents`) feed only the modules that import it, and are left
//!    to their ports; the scan still reads those lines as the script does, so what it keeps is
//!    the same.
//! 4. Offsets are byte offsets, where the script's are character offsets: each is taken and used
//!    on one string, so the two agree on every text.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;
use crate::text::py_str_list;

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
    paths: &["crates/wz-integration-tests/src/lib.rs"],
    env: &[],
    outside: &[],
};

const TESTS_DIR: &str = "crates/wz-integration-tests/tests";
const LIB_RS: &str = "crates/wz-integration-tests/src/lib.rs";

/// The functions that resolve a foreign binary or library, and the proof class of each.
const FOREIGN_ROOTS: &[(&str, &str)] = &[
    ("zenoh_pico_cli_binary", "pico"),
    ("zenoh_pico_mcdecl_cli_binary", "pico"),
    ("zenoh_pico_reth_cli_binary", "pico"),
    ("zenoh_pico_nofrag_cli_binary", "pico"),
    ("zenohd_binary", "zenohd"),
    ("zenohd_unixpipe_binary", "zenohd"),
    ("zenohd_vsock_binary", "zenohd"),
    ("zenohd_shm_binary", "zenohd"),
    ("zenohd_stats_binary", "zenohd"),
    ("zenoh_shm_example_binary", "zenoh-core"),
    ("zenoh_ext_example_binary", "zenoh-ext"),
    ("zenoh_core_example_binary", "zenoh-core"),
    ("wz_zenoh_oracle_binary", "zenoh-core"),
    ("zenoh_pico_shared_library", "pico-lib"),
    ("zenoh_pico_library_dir", "pico-lib"),
    ("zenoh_pico_mcdecl_library_dir", "pico-lib"),
    ("zenoh_pico_integration_library_dir", "pico-lib"),
    ("zenoh_pico_default_library_dir", "pico-lib"),
    ("zenoh_c_shared_library", "zenoh-c-lib"),
    // The same reference library reached as its headers and library directory, which the
    // twice-and-diff legs compile a probe against and link it to. It is the resolver the one above
    // calls, not one that calls it, so the helper graph does not carry the class to it.
    ("zenoh_c_oracle", "zenoh-c-lib"),
    // The conformance suite's register of its upper testers: programs, some built above zenoh-pico's
    // library, zenoh's crate and zenoh-c's, that a test starts by the fixture a row names. The
    // register is what every such test reads, and which library a run is above is its data and no
    // name here, so the class names none and no proof kind takes it: such a test says what it grades
    // (`none -- ..`), and a claim of an implementation's proof from it is refused (A4-7).
    ("UpperTesterFile", "upper-tester"),
];

/// The functions that resolve a wz binary (external, not foreign), and its package.
const WZ_BINARY_ROOTS: &[(&str, &str)] = &[
    ("wz_ap_demo_binary", "wz-ap-demo"),
    // The demo built in the form a test states; it reaches the build through
    // `workspace_binary_with`, not through the resolver above.
    ("wz_ap_demo_binary_with", "wz-ap-demo"),
    ("wz_e2e_pubsub_binary", "wz-e2e-pubsub"),
    ("wz_e2e_queryable_binary", "wz-e2e-queryable"),
    ("wz_e2e_zget_binary", "wz-e2e-zget"),
    ("wz_e2e_liveliness_binary", "wz-e2e-liveliness"),
    ("wz_e2e_liveliness_token_binary", "wz-e2e-liveliness-token"),
    ("wz_e2e_declare_observer_binary", "wz-e2e-declare-observer"),
    ("wz_capi_pico_cdylib", "wz-capi-pico"),
    ("wz_held_listener_binary", "wz-capi-pico"),
    ("wz_dialer_binary", "wz-capi-pico"),
    ("wz_capi_c_cdylib", "wz-capi-c"),
];

/// Linking the real zenoh-pico C library in-process.
const PICO_FFI_CRATE: &str = "zenoh_pico_sys";

/// The package a file that drives no wz binary runs in: the harness's own.
const IN_PROCESS_PKG: &str = "wz-integration-tests";

/// The proof kinds a claim may name.
const KINDS: [&str; 11] = [
    "wz->pico",
    "pico->wz",
    "wz->zenohd",
    "zenohd->wz",
    "wz->zenoh-ext",
    "zenoh-ext->wz",
    "wz->zenoh",
    "zenoh->wz",
    "wz->zenoh-c",
    "zenoh-c->wz",
    "codec-parity",
];

/// The claim grammar, its kind alternation derived from [`KINDS`], longest first.
static CLAIM_RE: LazyLock<Re> = LazyLock::new(|| {
    let mut kinds = KINDS.to_vec();
    kinds.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    let alternation: Vec<String> = kinds.iter().map(|k| pyre::escape(k)).collect();
    Re::new(
        &format!(
            r"^\s*//[/!]?\s*wz-proves:\s*(?P<atom>[A-Za-z0-9_-]+)\s+(?P<kind>{})\s*(?P<partial>partial)?\s*$",
            alternation.join("|")
        ),
        pyre::NONE,
    )
});
static TEST_ATTR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*#\[(?:tokio::)?test\b", pyre::NONE));
static IGNORE_REASON_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"[ \t]*#\[\s*ignore\s*=\s*"(?P<reason>(?:[^"\\]|\\.)*)"\s*\]"#,
        pyre::S,
    )
});
static FN_LINE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:pub )?(?:async )?fn ([A-Za-z0-9_]+)", pyre::NONE));
static FN_ANY_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z0-9_]+)", pyre::NONE));
static CHUNK_SPLIT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\n    (?=(?:pub )?fn |impl\b)", pyre::NONE));
/// A constant of the harness module, its name and what it is made of. A helper reaches a root
/// through one that holds the resolver as a value (a leg's run names the binary it spawns in a
/// field of it), so it is a helper of its own name, its text no part of the `fn` written before it.
static HELPER_CONST_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\n    (?:pub )?(?:const|static) ([A-Z][A-Za-z0-9_]*)\s*:([\s\S]*?;)(?=\n)",
        pyre::NONE,
    )
});
static IMPL_TYPE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"impl(?:<[^>]*>)?\s+(?:[A-Za-z0-9_:<>']+\s+for\s+)?([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});
static FFI_USE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\buse\s+{PICO_FFI_CRATE}\s*::\s*(\{{[^}}]*\}}|[A-Za-z0-9_]+)"),
        pyre::NONE,
    )
});
/// The crate imported under another name, which a body then calls the library through.
static FFI_ALIAS_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\buse\s+{PICO_FFI_CRATE}\s+as\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"),
        pyre::NONE,
    )
});
static FFI_PATH_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"{PICO_FFI_CRATE}\s*::\s*([A-Za-z0-9_]+)"),
        pyre::NONE,
    )
});
static STRING_LIT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"\\\n]*)""#, pyre::NONE));
static LET_BOUND_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\b", pyre::NONE));
static REACHED_AS_CALL_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:\.|::)\s*([A-Za-z_][A-Za-z0-9_]*)|\b([A-Za-z_][A-Za-z0-9_]*)\s*\(",
        pyre::NONE,
    )
});
static FN_PARAMS_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z0-9_]+)\s*(?:<[^{;]*?>)?\s*\(", pyre::NONE));
static PARAM_SPLIT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r",(?![^()\[\]<>]*[)\]>])", pyre::NONE));
static PARAM_NAME_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:", pyre::NONE));
/// `use super::<module>::..`, or `use crate::<module>::..`, which names a module of the test
/// target's root the same way.
static SIBLING_USE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\buse\s+(super|crate)\s*::\s*([A-Za-z0-9_]+)\s*::\s*(\{[^{}]*\}|[A-Za-z0-9_]+(?:\s+as\s+[A-Za-z0-9_]+)?)",
        pyre::NONE,
    )
});
/// What a reader that matched an `#[ignore = ".."]` within one line would find.
static LINE_IGNORE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"#\[ignore\s*=\s*"(.*?)"\s*\]"#, pyre::NONE));

fn foreign_class(ident: &str) -> Option<&'static str> {
    FOREIGN_ROOTS
        .iter()
        .find(|(root, _)| *root == ident)
        .map(|(_, class)| *class)
}

fn wz_package(ident: &str) -> Option<&'static str> {
    WZ_BINARY_ROOTS
        .iter()
        .find(|(root, _)| *root == ident)
        .map(|(_, package)| *package)
}

/// The identifiers `re.findall(r"[A-Za-z0-9_]+", text)` finds, as a set.
fn idents(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// `text[a:b]` as Python slices it: empty when `a >= b`, cut at the end.
fn sl(text: &str, a: usize, b: usize) -> &str {
    let b = b.min(text.len());
    if a >= b {
        ""
    } else {
        &text[a..b]
    }
}

/// `re.split(pattern, text)` of a pattern with no group.
fn split<'t>(pattern: &Re, text: &'t str) -> Vec<&'t str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for m in pattern.finditer(text) {
        parts.push(&text[from..m.start()]);
        from = m.end();
    }
    parts.push(&text[from..]);
    parts
}

const RUST_ESCAPES: [(char, char); 7] = [
    ('n', '\n'),
    ('t', '\t'),
    ('r', '\r'),
    ('0', '\0'),
    ('"', '"'),
    ('\'', '\''),
    ('\\', '\\'),
];

/// Resolve the escapes a Rust string literal carries, line continuation included.
pub(crate) fn unescape_rust_string(lit: &str) -> String {
    let chars: Vec<char> = lit.chars().collect();
    let mut out = String::new();
    let (mut i, n) = (0, chars.len());
    while i < n {
        let c = chars[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= n {
            break;
        }
        let e = chars[i];
        i += 1;
        if e == '\n' {
            while i < n && " \t\r".contains(chars[i]) {
                i += 1;
            }
            continue;
        }
        out.push(
            RUST_ESCAPES
                .iter()
                .find(|(k, _)| *k == e)
                .map_or(e, |(_, v)| *v),
        );
    }
    out
}

/// Offset of every line start: 0 and every offset after a `\n`.
fn line_starts_of(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
    starts
}

/// `bisect.bisect_right(starts, pos) - 1`: the line `pos` is on.
fn line_index(starts: &[usize], pos: usize) -> usize {
    starts.partition_point(|s| *s <= pos).saturating_sub(1)
}

/// `#[...]` attributes as {first line index: last line index}, read from CODE.
fn attribute_spans(code: &str) -> BTreeMap<usize, usize> {
    let starts = line_starts_of(code);
    let bytes = code.as_bytes();
    let mut spans = BTreeMap::new();
    for (at, _) in code.match_indices("#[") {
        let (mut i, mut depth) = (at + 2, 1);
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        if depth > 0 {
            continue;
        }
        spans.insert(line_index(&starts, at), line_index(&starts, i - 1));
    }
    spans
}

/// The reason of the `#[ignore = ".."]` that begins on raw line `idx`.
fn ignore_reason_at(raw: &str, starts: &[usize], idx: usize) -> Option<String> {
    let m = IGNORE_REASON_RE.match_(sl(raw, starts[idx], raw.len()))?;
    Some(unescape_rust_string(m.g(1)))
}

fn is_ident_char(c: char) -> bool {
    py::is_alnum(c) || c == '_'
}

/// Blank out comments, string literals and char literals, preserving line structure: every
/// stripped character becomes one space and every newline stays.
pub fn strip_code(src: &str) -> String {
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let mut out = String::with_capacity(src.len());
    let keep = |out: &mut String, ch: char| out.push(if ch == '\n' { '\n' } else { ' ' });
    let mut i = 0;
    while i < n {
        let c = s[i];
        if c == '/' && i + 1 < n && s[i + 1] == '/' {
            while i < n && s[i] != '\n' {
                keep(&mut out, s[i]);
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && s[i + 1] == '*' {
            let mut depth = 0;
            while i < n {
                if s[i] == '/' && i + 1 < n && s[i + 1] == '*' {
                    depth += 1;
                    keep(&mut out, s[i]);
                    keep(&mut out, s[i + 1]);
                    i += 2;
                    continue;
                }
                if s[i] == '*' && i + 1 < n && s[i + 1] == '/' {
                    depth -= 1;
                    keep(&mut out, s[i]);
                    keep(&mut out, s[i + 1]);
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                keep(&mut out, s[i]);
                i += 1;
            }
            continue;
        }
        // A raw string: r"..", r#".."#, br##".."##.
        let after_r = if c == 'b' && s.get(i + 1) == Some(&'r') {
            Some(i + 2)
        } else if c == 'r' {
            Some(i + 1)
        } else {
            None
        };
        if let Some(mut j) = after_r {
            let hashes_from = j;
            while j < n && s[j] == '#' {
                j += 1;
            }
            let opens = j < n && s[j] == '"';
            if opens && (i == 0 || !is_ident_char(s[i - 1])) {
                let hashes = j - hashes_from;
                let body = j + 1;
                let end = (body..n)
                    .find(|&k| {
                        s[k] == '"'
                            && k + hashes < n
                            && s[k + 1..=k + hashes].iter().all(|h| *h == '#')
                    })
                    .map_or(n, |k| k + 1 + hashes);
                while i < end {
                    keep(&mut out, s[i]);
                    i += 1;
                }
                continue;
            }
        }
        if c == '"' {
            keep(&mut out, c);
            i += 1;
            while i < n {
                if s[i] == '\\' {
                    keep(&mut out, s[i]);
                    i += 1;
                    if i < n {
                        keep(&mut out, s[i]);
                        i += 1;
                    }
                    continue;
                }
                if s[i] == '"' {
                    keep(&mut out, s[i]);
                    i += 1;
                    break;
                }
                keep(&mut out, s[i]);
                i += 1;
            }
            continue;
        }
        // A char literal, but not a lifetime: a lifetime is a quote, a letter or `_`, and a third
        // character that is not a quote.
        if c == '\'' {
            let lifetime = i + 2 < n
                && (s[i + 1].is_ascii_alphabetic() || s[i + 1] == '_')
                && s[i + 2] != '\'';
            if !lifetime {
                let j = if i + 1 < n && s[i + 1] == '\\' {
                    i + 3
                } else {
                    i + 2
                };
                if j < n && s[j] == '\'' {
                    while i <= j {
                        keep(&mut out, s[i]);
                        i += 1;
                    }
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// How a file of the tree is named in a message: under the corpus's root when it has one.
fn shown(corpus: &Corpus, rel: &str) -> String {
    match corpus.root() {
        Some(root) => root.join(rel).display().to_string(),
        None => rel.to_string(),
    }
}

/// Every `common::*` helper of the harness library, mapped to its source text: a `fn` at the
/// module's indent is a helper of its name, a constant one of its name, an `impl` block one of
/// its type's name.
fn helper_chunks(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    let raw = match corpus.text(LIB_RS) {
        Ok(Some(raw)) => raw,
        Ok(None) => {
            return Err(format!(
                "crossimpl_corpus: {} is missing",
                shown(corpus, LIB_RS)
            ))
        }
        Err(e) => return Err(format!("crossimpl_corpus: {}: {e}", shown(corpus, LIB_RS))),
    };
    let src = strip_code(raw);
    let mut chunks: BTreeMap<String, String> = HELPER_CONST_RE
        .finditer(&src)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
        .collect();
    let src = HELPER_CONST_RE.sub(&src, |_| String::new());
    for part in split(&CHUNK_SPLIT_RE, &src).into_iter().skip(1) {
        if let Some(m) = FN_LINE_RE.match_(part) {
            let name = m.g(1);
            let at = m.end() - name.len();
            chunks.insert(name.to_string(), part[at..].to_string());
            continue;
        }
        if let Some(m) = IMPL_TYPE_RE.match_(part) {
            let chunk = chunks.entry(m.g(1).to_string()).or_default();
            chunk.push('\n');
            chunk.push_str(part);
        }
    }
    Ok(chunks)
}

/// A helper's foreign classes, and a helper's wz packages.
type ByHelper = BTreeMap<String, BTreeSet<&'static str>>;

/// Every `common::*` helper resolved transitively to the foreign classes and the wz packages it
/// can reach, through the call graph.
fn helper_classes(corpus: &Corpus) -> Result<(ByHelper, ByHelper), String> {
    let chunks = helper_chunks(corpus)?;

    fn resolve(
        chunks: &BTreeMap<String, String>,
        name: &str,
        seen: &BTreeSet<String>,
    ) -> (BTreeSet<&'static str>, BTreeSet<&'static str>) {
        let mut classes = BTreeSet::new();
        let mut pkgs = BTreeSet::new();
        if seen.contains(name) {
            return (classes, pkgs);
        }
        let Some(body) = chunks.get(name) else {
            return (classes, pkgs);
        };
        let mut seen = seen.clone();
        seen.insert(name.to_string());
        for ident in idents(body) {
            if let Some(class) = foreign_class(ident) {
                classes.insert(class);
            }
            if let Some(package) = wz_package(ident) {
                pkgs.insert(package);
            }
            if chunks.contains_key(ident) && ident != name {
                let (sub_c, sub_p) = resolve(chunks, ident, &seen);
                classes.extend(sub_c);
                pkgs.extend(sub_p);
            }
        }
        (classes, pkgs)
    }

    let mut by_helper = ByHelper::new();
    let mut pkgs_by_helper = ByHelper::new();
    for name in chunks.keys() {
        let (classes, pkgs) = resolve(&chunks, name, &BTreeSet::new());
        if !classes.is_empty() {
            by_helper.insert(name.clone(), classes);
        }
        if !pkgs.is_empty() {
            pkgs_by_helper.insert(name.clone(), pkgs);
        }
    }
    if chunks.is_empty() || by_helper.is_empty() {
        return Err(format!(
            "crossimpl_corpus: resolved NO harness helpers from {}. The `pub mod common` \
             fn-indent split has broken (a reformat?), and every derived number would \
             silently shrink with the corpus. Fix the parser -- do not let this pass.",
            shown(corpus, LIB_RS)
        ));
    }
    Ok((by_helper, pkgs_by_helper))
}

/// The end of the brace block opening at `open_at`: the offset of its closing brace, or the end.
fn block_end(code: &str, open_at: usize) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 0;
    let mut i = open_at;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    i
}

/// Every `fn NAME` in one file, mapped to its brace-matched body; a name defined twice gets both.
fn local_fn_bodies(code: &str) -> BTreeMap<String, String> {
    let mut bodies: BTreeMap<String, String> = BTreeMap::new();
    for m in FN_ANY_RE.finditer(code) {
        let Some(open_at) = code[m.end()..].find('{').map(|at| m.end() + at) else {
            continue;
        };
        let end = block_end(code, open_at);
        bodies
            .entry(m.g(1).to_string())
            .or_default()
            .push_str(&code[open_at..end]);
    }
    bodies
}

/// Names a file pulls in from `zenoh_pico_sys`.
fn pico_ffi_imports(code: &str) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for m in FFI_USE_RE.finditer(code) {
        names.extend(idents(m.g(1)).into_iter().map(str::to_string));
    }
    for m in FFI_PATH_RE.finditer(code) {
        names.insert(m.g(1).to_string());
    }
    // `use zenoh_pico_sys as pico;` names the crate itself, so a body that says `pico::_z_..`
    // calls the library as surely as one that names the crate.
    for m in FFI_ALIAS_RE.finditer(code) {
        names.insert(m.g(1).to_string());
    }
    names.remove("self");
    names
}

/// Call edges a re-exec harness makes through a string literal naming a function of its file.
fn reexec_edges(local: &BTreeMap<String, String>) -> BTreeMap<String, BTreeSet<String>> {
    let mut edges = BTreeMap::new();
    for (name, body) in local {
        let found: BTreeSet<String> = STRING_LIT_RE
            .finditer(body)
            .iter()
            .map(|m| m.g(1))
            .filter(|lit| local.contains_key(*lit))
            .map(str::to_string)
            .collect();
        if !found.is_empty() {
            edges.insert(name.clone(), found);
        }
    }
    edges
}

/// The identifiers through which one body can reach a function or a root: a name the body binds
/// with `let` (or a parameter) is the local, unless the body also calls it.
fn referenced<'b>(body: &'b str, params: Option<&BTreeSet<String>>) -> BTreeSet<&'b str> {
    let called: BTreeSet<&str> = REACHED_AS_CALL_RE
        .finditer(body)
        .iter()
        .map(|m| m.get(1).unwrap_or_else(|| m.g(2)))
        .collect();
    let mut bound: BTreeSet<&str> = LET_BOUND_RE.finditer(body).iter().map(|m| m.g(1)).collect();
    if let Some(params) = params {
        bound.extend(params.iter().map(String::as_str));
    }
    idents(body)
        .into_iter()
        .filter(|ident| !bound.contains(ident) || called.contains(ident))
        .collect()
}

/// Every `fn NAME` in one file, mapped to the names its parameters bind; a name defined twice
/// keeps the parameters both definitions share.
fn local_fn_params(code: &str) -> BTreeMap<String, BTreeSet<String>> {
    let bytes = code.as_bytes();
    let mut params: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for m in FN_PARAMS_RE.finditer(code) {
        let (mut depth, mut i) = (1, m.end());
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let list = sl(code, m.end(), i.saturating_sub(1));
        let names: BTreeSet<String> = split(&PARAM_SPLIT_RE, list)
            .into_iter()
            .filter_map(|part| PARAM_NAME_RE.match_(part).map(|pm| pm.g(1).to_string()))
            .collect();
        let name = m.g(1).to_string();
        let merged = match params.get(&name) {
            Some(before) => before.intersection(&names).cloned().collect(),
            None => names,
        };
        params.insert(name, merged);
    }
    params
}

/// One file's call graph: its functions' bodies and parameters, its re-exec edges and the names
/// it imports from the linked pico.
struct Graph {
    local: BTreeMap<String, String>,
    params: BTreeMap<String, BTreeSet<String>>,
    edges: BTreeMap<String, BTreeSet<String>>,
    ffi: BTreeSet<String>,
}

impl Graph {
    fn of(raw: &str, code: &str) -> Graph {
        Graph {
            local: local_fn_bodies(code),
            params: local_fn_params(code),
            edges: reexec_edges(&local_fn_bodies(raw)),
            ffi: pico_ffi_imports(code),
        }
    }

    /// Walks the functions reachable from `start`, handing each reached identifier to `visit`
    /// (which may stop the walk by returning true); `all` hands every identifier of each body,
    /// not only the referenced ones.
    fn walk(&self, start: &str, all: bool, mut visit: impl FnMut(&str) -> bool) -> bool {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut stack: Vec<&str> = vec![start];
        while let Some(name) = stack.pop() {
            if !seen.insert(name) {
                continue;
            }
            let Some(body) = self.local.get(name) else {
                continue;
            };
            if all {
                for ident in idents(body) {
                    if visit(ident) {
                        return true;
                    }
                }
            }
            for ident in referenced(body, self.params.get(name)) {
                if !all && visit(ident) {
                    return true;
                }
                if self.local.contains_key(ident) && !seen.contains(ident) {
                    stack.push(ident);
                }
            }
            if let Some(targets) = self.edges.get(name) {
                for target in targets {
                    if !seen.contains(target.as_str()) {
                        stack.push(target.as_str());
                    }
                }
            }
        }
        false
    }

    /// The foreign classes one function can reach.
    fn reachable_classes(&self, fn_name: &str, by_helper: &ByHelper) -> BTreeSet<&'static str> {
        let mut classes = BTreeSet::new();
        self.walk(fn_name, false, |ident| {
            if let Some(class) = foreign_class(ident) {
                classes.insert(class);
            }
            if let Some(more) = by_helper.get(ident) {
                classes.extend(more.iter().copied());
            }
            if ident == PICO_FFI_CRATE || self.ffi.contains(ident) {
                classes.insert("codec");
            }
            false
        });
        classes
    }

    /// Every identifier one function can reach.
    fn reachable_idents(&self, fn_name: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.walk(fn_name, true, |ident| {
            out.insert(ident.to_string());
            false
        });
        out
    }

    /// Whether one test reaches an external binary.
    fn reachable_external(&self, fn_name: &str, by_helper: &ByHelper, pkgs: &ByHelper) -> bool {
        self.walk(fn_name, false, |ident| {
            foreign_class(ident).is_some()
                || by_helper.contains_key(ident)
                || wz_package(ident).is_some()
                || pkgs.contains_key(ident)
        })
    }
}

/// One `#[test]` of a corpus file: what the listing modes and the selftest read of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TestFn {
    name: String,
    line: usize,
    /// (atom, kind, partial), in the order the claim lines run.
    claims: Vec<(String, String, bool)>,
    has_ignore: bool,
    /// The reason of its `#[ignore]`, continuations joined; None for a bare one or none.
    ignore_reason: Option<String>,
    /// The classes this test reaches, as opposed to the ones its file reaches.
    classes: BTreeSet<&'static str>,
    spawns_external: bool,
}

/// One file of the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusFile {
    /// Its path, relative to the root.
    pub path: String,
    pub classes: BTreeSet<&'static str>,
    spawns_external: bool,
    tests: Vec<TestFn>,
    /// The wz binaries it drives, sorted, or the harness's own package when it drives none.
    pub binaries: Vec<&'static str>,
}

/// The reason `ignore_reason_at` reads, or `before` when it reads none or an empty one
/// (Python's `or`).
fn reason_or(read: Option<String>, before: Option<String>) -> Option<String> {
    read.filter(|r| !r.is_empty()).or(before)
}

/// One file of the corpus, `raw` its text, with the helpers `by_helper` and `pkgs_by_helper` resolve.
fn scan_file(path: &str, raw: &str, by_helper: &ByHelper, pkgs_by_helper: &ByHelper) -> CorpusFile {
    let code = strip_code(raw);
    let ids = idents(&code);
    let mut classes: BTreeSet<&'static str> = BTreeSet::new();
    let mut pkgs: BTreeSet<&'static str> = BTreeSet::new();
    for ident in &ids {
        if let Some(class) = foreign_class(ident) {
            classes.insert(class);
        }
        if let Some(more) = by_helper.get(*ident) {
            classes.extend(more.iter().copied());
        }
        if let Some(package) = wz_package(ident) {
            pkgs.insert(package);
        }
        if let Some(more) = pkgs_by_helper.get(*ident) {
            pkgs.extend(more.iter().copied());
        }
    }
    if ids.contains(PICO_FFI_CRATE) {
        classes.insert("codec");
    }
    let spawns_external = !pkgs.is_empty()
        || ids
            .iter()
            .any(|i| foreign_class(i).is_some() || by_helper.contains_key(*i));
    let graph = Graph::of(raw, &code);

    let lines = py::splitlines(raw);
    let mut code_lines = py::splitlines(&code);
    while code_lines.len() < lines.len() {
        code_lines.push("");
    }
    let mut line_starts = line_starts_of(raw);
    while line_starts.len() < lines.len() {
        line_starts.push(raw.len());
    }
    let attr_first_line: BTreeMap<usize, usize> = attribute_spans(&code)
        .into_iter()
        .map(|(first, last)| (last, first))
        .collect();

    let mut tests = Vec::new();
    let mut pending: Vec<(String, String, bool)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let stripped = py::strip(line);
        if let Some(m) = CLAIM_RE.match_(line) {
            pending.push((m.g(1).to_string(), m.g(2).to_string(), m.get(3).is_some()));
            continue;
        }
        // A line naming the marker that is no claim (a `none` declaration, a malformed claim)
        // keeps the run going.
        if line.contains("wz-proves") {
            continue;
        }
        if TEST_ATTR_RE.match_(code_lines[idx]).is_some() {
            let mut has_ignore = false;
            let mut ignore_reason: Option<String> = None;
            // The attributes above the `#[test]`, one attribute at a time.
            let mut above = idx;
            while above > 0 {
                let Some(&start) = attr_first_line.get(&(above - 1)) else {
                    break;
                };
                if py::strip(code_lines[start]).starts_with("#[ignore") {
                    has_ignore = true;
                    ignore_reason =
                        reason_or(ignore_reason_at(raw, &line_starts, start), ignore_reason);
                }
                above = start;
            }
            let mut fn_name = "?".to_string();
            for (j, code_line) in code_lines.iter().enumerate().skip(idx) {
                let s = py::strip(code_line);
                if s.starts_with("#[ignore") {
                    has_ignore = true;
                    ignore_reason =
                        reason_or(ignore_reason_at(raw, &line_starts, j), ignore_reason);
                }
                if let Some(fm) = FN_LINE_RE.match_(s) {
                    fn_name = fm.g(1).to_string();
                    break;
                }
            }
            tests.push(TestFn {
                classes: graph.reachable_classes(&fn_name, by_helper),
                spawns_external: graph.reachable_external(&fn_name, by_helper, pkgs_by_helper),
                name: fn_name,
                line: idx + 1,
                claims: std::mem::take(&mut pending),
                has_ignore,
                ignore_reason,
            });
            continue;
        }
        if stripped.starts_with("//") || stripped.is_empty() {
            continue;
        }
        pending.clear();
    }
    let binaries = if pkgs.is_empty() {
        vec![IN_PROCESS_PKG]
    } else {
        pkgs.into_iter().collect()
    };
    CorpusFile {
        path: path.to_string(),
        classes,
        spawns_external,
        tests,
        binaries,
    }
}

/// The modules one file imports from: the anchor (`super` or `crate`) and the module.
type ImportedModule = (String, String);

/// `use super::<module>::{..}` and `use crate::<module>::{..}` in one file:
/// (anchor, module) -> {name here: item there}.
fn sibling_imports(code: &str) -> BTreeMap<ImportedModule, BTreeMap<String, String>> {
    let mut out: BTreeMap<ImportedModule, BTreeMap<String, String>> = BTreeMap::new();
    for m in SIBLING_USE_RE.finditer(code) {
        let items = m.g(3).trim_matches(|c| matches!(c, '{' | '}' | ' ' | '\n'));
        let names = out
            .entry((m.g(1).to_string(), m.g(2).to_string()))
            .or_default();
        for item in items.split(',') {
            let words = py::split_ws(item);
            match words.as_slice() {
                [] | ["self"] => {}
                [there, "as", here] => {
                    names.insert(here.to_string(), there.to_string());
                }
                [first, ..] => {
                    names.insert(first.to_string(), first.to_string());
                }
            }
        }
    }
    out
}

/// The names of every `fn` inside an `impl` block that names `type_name`.
fn impl_methods(code: &str, type_name: &str) -> BTreeSet<String> {
    let header = Re::new(
        &format!(r"\bimpl\b[^{{;]*\b{}\b[^{{;]*\{{", pyre::escape(type_name)),
        pyre::NONE,
    );
    let mut names = BTreeSet::new();
    for m in header.finditer(code) {
        let end = block_end(code, m.end() - 1);
        for f in FN_ANY_RE.finditer(sl(code, m.end(), end)) {
            names.insert(f.g(1).to_string());
        }
    }
    names
}

/// The file `#[path = ".."] mod <module>;` names in `parent`, the `mod.rs` or `main.rs` that
/// declares it, or none where `parent` states no path for the module. Read from the raw text, as
/// [`strip_code`] blanks the string the path is; an attribute in a comment is none. A stated path
/// whose file is missing is a failure: the compiler reads no other file for it.
fn declared_elsewhere(
    corpus: &Corpus,
    parent: &str,
    module: &str,
) -> Result<Option<String>, String> {
    let Ok(Some(raw)) = corpus.text(parent) else {
        return Ok(None);
    };
    let declaration = Re::new(
        &format!(
            r#"^[ \t]*#\[path\s*=\s*"([^"]+)"\s*\]\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+{}\s*;"#,
            pyre::escape(module)
        ),
        pyre::M,
    );
    let Some(declared) = declaration.search(raw) else {
        return Ok(None);
    };
    let target = py::normpath(&py::join(&py::dirname(parent), declared.g(1)));
    if corpus.file(&target).is_none() {
        return Err(format!(
            "crossimpl_corpus: {} declares `mod {module};` at {}, and no file is there.",
            shown(corpus, parent),
            declared.g(1)
        ));
    }
    Ok(Some(target))
}

/// The file of `module`, a child of the module whose `mod.rs` or `main.rs` `dir` holds: where
/// its declaration there says by `#[path]`, or beside that file.
fn module_in(corpus: &Corpus, dir: &str, module: &str) -> Result<Option<String>, String> {
    for parent in ["mod.rs", "main.rs"] {
        let declared = declared_elsewhere(corpus, &py::join(dir, parent), module)?;
        if declared.is_some() {
            return Ok(declared);
        }
    }
    Ok([
        py::join(dir, &format!("{module}.rs")),
        py::join(&py::join(dir, module), "mod.rs"),
    ]
    .into_iter()
    .find(|candidate| corpus.file(candidate).is_some()))
}

/// The file `use super::<module>` names from `path`, or the file `use crate::<module>` names:
/// a module of the test target's root, the nearest directory above `path` that holds a
/// `main.rs`, below the `tests` directory. Either is where its parent's `#[path]` puts it, if
/// that states one.
fn sibling_path(corpus: &Corpus, path: &str, anchor: &str, module: &str) -> Result<String, String> {
    if anchor == "crate" {
        let mut dir = py::dirname(path);
        loop {
            if corpus.file(&py::join(&dir, "main.rs")).is_some() {
                if let Some(found) = module_in(corpus, &dir, module)? {
                    return Ok(found);
                }
                break;
            }
            let up = py::dirname(&dir);
            if py::basename(&dir) == "tests" || up == dir {
                break;
            }
            dir = up;
        }
        return Err(format!(
            "crossimpl_corpus: {} imports `crate::{module}`, which is neither {module}.rs nor \
             {module}/mod.rs beside the main.rs of its test target. Teach _sibling_path the module \
             layout it uses -- do not let the import go unread.",
            shown(corpus, path)
        ));
    }
    if let Some(found) = module_in(corpus, &py::dirname(path), module)? {
        return Ok(found);
    }
    Err(format!(
        "crossimpl_corpus: {} imports `super::{module}`, which is neither {module}.rs nor \
         {module}/mod.rs beside it, nor at a `#[path]` its parent states. Teach _sibling_path the module layout it uses -- do not let \
         the import go unread.",
        shown(corpus, path)
    ))
}

/// The scan over several files, each with the helpers its sibling imports add.
struct Scanner<'c> {
    corpus: &'c Corpus,
    by_helper: &'c ByHelper,
    pkgs_by_helper: &'c ByHelper,
    memo: BTreeMap<String, (ByHelper, ByHelper)>,
}

impl<'c> Scanner<'c> {
    fn raw(&self, path: &str) -> Result<&'c str, String> {
        match self.corpus.text(path) {
            Ok(Some(raw)) => Ok(raw),
            Ok(None) => Err(format!(
                "crossimpl_corpus: {} is missing",
                shown(self.corpus, path)
            )),
            Err(e) => Err(format!(
                "crossimpl_corpus: {}: {e}",
                shown(self.corpus, path)
            )),
        }
    }

    fn helpers_of(
        &mut self,
        path: &str,
        seen: &BTreeSet<String>,
    ) -> Result<(ByHelper, ByHelper), String> {
        if let Some(known) = self.memo.get(path) {
            return Ok(known.clone());
        }
        let code = strip_code(self.raw(path)?);
        let mut classes = self.by_helper.clone();
        let mut pkgs = self.pkgs_by_helper.clone();
        for ((anchor, module), names) in sibling_imports(&code) {
            let sib = sibling_path(self.corpus, path, &anchor, &module)?;
            if seen.contains(&sib) || sib == path {
                continue;
            }
            let mut deeper = seen.clone();
            deeper.insert(path.to_string());
            let (sib_classes, sib_pkgs) = self.helpers_of(&sib, &deeper)?;
            let sib_raw = self.raw(&sib)?;
            let sib_code = strip_code(sib_raw);
            let graph = Graph::of(sib_raw, &sib_code);
            for (here, there) in names {
                let mut starts: Vec<String> = Vec::new();
                if graph.local.contains_key(&there) {
                    starts.push(there.clone());
                }
                starts.extend(impl_methods(&sib_code, &there));
                let mut ids: BTreeSet<String> = BTreeSet::new();
                for start in &starts {
                    ids.extend(graph.reachable_idents(start));
                }
                let mut c: BTreeSet<&'static str> = BTreeSet::new();
                let mut p: BTreeSet<&'static str> = BTreeSet::new();
                for ident in &ids {
                    if let Some(class) = foreign_class(ident) {
                        c.insert(class);
                    }
                    if let Some(more) = sib_classes.get(ident) {
                        c.extend(more.iter().copied());
                    }
                    if let Some(package) = wz_package(ident) {
                        p.insert(package);
                    }
                    if let Some(more) = sib_pkgs.get(ident) {
                        p.extend(more.iter().copied());
                    }
                }
                if ids.contains(PICO_FFI_CRATE) || ids.iter().any(|i| graph.ffi.contains(i)) {
                    c.insert("codec");
                }
                if !c.is_empty() {
                    classes.entry(here.clone()).or_default().extend(c);
                }
                if !p.is_empty() {
                    pkgs.entry(here).or_default().extend(p);
                }
            }
        }
        if seen.is_empty() {
            self.memo
                .insert(path.to_string(), (classes.clone(), pkgs.clone()));
        }
        Ok((classes, pkgs))
    }
}

/// [`scan_file`] over `paths`, each with the helpers its sibling imports add.
fn scan_files(
    corpus: &Corpus,
    paths: &[String],
    by_helper: &ByHelper,
    pkgs_by_helper: &ByHelper,
) -> Result<Vec<CorpusFile>, String> {
    let mut scanner = Scanner {
        corpus,
        by_helper,
        pkgs_by_helper,
        memo: BTreeMap::new(),
    };
    let mut out = Vec::new();
    for path in paths {
        let (classes, pkgs) = scanner.helpers_of(path, &BTreeSet::new())?;
        out.push(scan_file(path, scanner.raw(path)?, &classes, &pkgs));
    }
    Ok(out)
}

/// The whole corpus: the harness helpers, then every test source of the integration tests.
pub fn scan_all(corpus: &Corpus) -> Result<Vec<CorpusFile>, String> {
    let (by_helper, pkgs_by_helper) = helper_classes(corpus)?;
    let paths = test_sources::require(corpus, TESTS_DIR, "the cross-implementation corpus")?;
    scan_files(corpus, &paths, &by_helper, &pkgs_by_helper)
}

/// The reason reader's own fixture: every shape a line-oriented reader got wrong, and the two
/// directions in which a looser reader would invent a reason.
const SELFTEST_FIXTURE: &str = r##"#[test]
#[ignore = "single line; Layer Z runs via --ignored"]
fn one_line_reason() {}

#[test]
#[ignore = "continued; \
            Layer Q runs via --ignored"]
fn continued_reason() {}

#[test]
#[ignore = "three; \
            parts; \
            Layer M runs via --ignored"]
fn thrice_continued_reason() {}

#[test]
#[ignore]
fn bare_ignore() {}

#[ignore = "above the test; \
            Layer Ewire runs via --ignored"]
#[test]
fn reason_above_the_test() {}

#[test]
#[ignore = "carries a \"quoted\" word; Layer G runs via --ignored"]
fn escaped_quote_in_reason() {}

#[test]
#[ignore = "mentions [a bracket] before Layer F runs via --ignored"]
fn bracket_in_reason() {}

/// A doc comment that merely writes #[ignore = "Layer Z runs via --ignored"]
/// must not become this test's reason.
#[test]
fn documented_but_not_ignored() {}

#[test]
fn plain_test() {}
"##;

const SELFTEST_EXPECTED: [(&str, Option<&str>); 9] = [
    (
        "one_line_reason",
        Some("single line; Layer Z runs via --ignored"),
    ),
    (
        "continued_reason",
        Some("continued; Layer Q runs via --ignored"),
    ),
    (
        "thrice_continued_reason",
        Some("three; parts; Layer M runs via --ignored"),
    ),
    ("bare_ignore", None),
    (
        "reason_above_the_test",
        Some("above the test; Layer Ewire runs via --ignored"),
    ),
    (
        "escaped_quote_in_reason",
        Some("carries a \"quoted\" word; Layer G runs via --ignored"),
    ),
    (
        "bracket_in_reason",
        Some("mentions [a bracket] before Layer F runs via --ignored"),
    ),
    ("documented_but_not_ignored", None),
    ("plain_test", None),
];
/// The tests whose reason a line-oriented reader cannot see at all, in sorted order.
const SELFTEST_LINE_BLIND: [&str; 3] = [
    "continued_reason",
    "reason_above_the_test",
    "thrice_continued_reason",
];
const SELFTEST_MUST_IGNORE: [&str; 7] = [
    "one_line_reason",
    "continued_reason",
    "thrice_continued_reason",
    "bare_ignore",
    "reason_above_the_test",
    "escaped_quote_in_reason",
    "bracket_in_reason",
];

/// A module that reaches zenohd through a function and through a type's method.
const SELFTEST_SIBLING: &str = "\
pub fn dialling() { let _ = zenohd_binary(); }
pub struct Rig;
impl Rig { pub fn start(&self) { dialling() } }
pub const BUDGET: u32 = 1;
pub fn quiet() {}
";
/// A local that shares a method's name: only the test that calls the method reaches zenohd.
const SELFTEST_SHADOW: &str = "\
struct Node;
impl Node { fn console(&self) -> u8 { let _ = zenohd_binary(); 0 } }
fn read(console: &str) -> usize { console.len() }

#[test]
fn a_local_named_like_a_method() { let console = \"line\"; read(console); }

#[test]
fn the_method_itself() { let node = Node; node.console(); }
";
const SELFTEST_IMPORTER: &str = "\
use super::sib::{dialling as dial, quiet, Rig, BUDGET};

#[test]
fn through_a_function() { dial(); }

#[test]
fn through_a_method() { let r = Rig; r.start(); }

#[test]
fn through_nothing() { quiet(); let _ = BUDGET; }
";
/// The linked library imported under another name: only the test whose call graph says `pico::`
/// reaches it, and a local of the alias's name reaches nothing.
const SELFTEST_ALIAS: &str = "\
use zenoh_pico_sys as pico;

fn ask() -> i8 { unsafe { pico::_z_probe() } }

#[test]
fn through_the_alias() { ask(); }

#[test]
fn a_local_named_like_the_alias() { let pico = 1; let _ = pico; }
";
/// A module of a test target's root, `use crate::drop::..` from a file below it: the type it
/// exports opens the wz binary its method resolves.
const SELFTEST_TARGET_MAIN: &str = "\
mod drop;
mod files;
";
const SELFTEST_TARGET_MODULE: &str = "\
pub struct Lib;
impl Lib { pub fn open() -> Lib { let _ = wz_capi_pico_cdylib(); Lib } }
pub fn quiet() {}
";
const SELFTEST_TARGET_USER: &str = "\
use crate::drop::{quiet, Lib};

#[test]
fn through_the_root() { let _ = Lib::open(); }

#[test]
fn through_nothing_there() { quiet(); }
";

/// Python's `repr` of an optional string.
fn repr_opt(value: Option<&str>) -> String {
    value.map_or_else(|| "None".to_string(), py::py_repr_str)
}

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// Python's `repr` of a dict, from its items' reprs.
fn repr_dict(items: &[(String, String)]) -> String {
    let inner: Vec<String> = items
        .iter()
        .map(|(k, v)| format!("{}: {v}", py::py_repr_str(k)))
        .collect();
    format!("{{{}}}", inner.join(", "))
}

fn sorted_classes(classes: &BTreeSet<&str>) -> String {
    py_str_list(&classes.iter().copied().collect::<Vec<_>>())
}

/// The selftest over `corpus` (whose harness library it resolves): its report, or the refusal
/// of a harness that resolves no helper.
fn selftest(corpus: &Corpus) -> Result<Report, String> {
    let (by_helper, pkgs_by_helper) = helper_classes(corpus)?;
    let mut report = Report::default();
    let mut ok = true;

    let cf = scan_file(
        "reason_reader_fixture.rs",
        SELFTEST_FIXTURE,
        &by_helper,
        &pkgs_by_helper,
    );
    let seen: BTreeMap<&str, Option<&str>> = cf
        .tests
        .iter()
        .map(|t| (t.name.as_str(), t.ignore_reason.as_deref()))
        .collect();
    let expected: BTreeSet<&str> = SELFTEST_EXPECTED.iter().map(|(n, _)| *n).collect();
    if seen.keys().copied().collect::<BTreeSet<_>>() != expected {
        report.err(format!(
            "SELFTEST the fixture's tests were not all found: got {}",
            py_str_list(&seen.keys().copied().collect::<Vec<_>>())
        ));
        report.code = 1;
        return Ok(report);
    }
    for (name, want) in SELFTEST_EXPECTED {
        if seen[name] != want {
            ok = false;
            report.err(format!(
                "SELFTEST {name}: reason is {}, expected {}",
                repr_opt(seen[name]),
                repr_opt(want)
            ));
        }
    }
    for t in &cf.tests {
        let want_ignored = SELFTEST_MUST_IGNORE.contains(&t.name.as_str());
        if t.has_ignore != want_ignored {
            ok = false;
            report.err(format!(
                "SELFTEST {}: has_ignore is {}, expected {}",
                t.name,
                py_bool(t.has_ignore),
                py_bool(want_ignored)
            ));
        }
    }

    let fixtures = Corpus::in_memory([
        ("fixture/sib.rs", SELFTEST_SIBLING),
        ("fixture/user.rs", SELFTEST_IMPORTER),
    ]);
    let paths = ["fixture/sib.rs".to_string(), "fixture/user.rs".to_string()];
    let scanned = scan_files(&fixtures, &paths, &by_helper, &pkgs_by_helper)?;
    let user = scanned
        .iter()
        .find(|c| py::basename(&c.path) == "user.rs")
        .expect("the importing fixture is scanned");
    let got: Vec<(String, Vec<&str>)> = user
        .tests
        .iter()
        .map(|t| (t.name.clone(), t.classes.iter().copied().collect()))
        .collect();
    let want: Vec<(String, Vec<&str>)> = vec![
        ("through_a_function".to_string(), vec!["zenohd"]),
        ("through_a_method".to_string(), vec!["zenohd"]),
        ("through_nothing".to_string(), vec![]),
    ];
    let mut got_sorted = got.clone();
    got_sorted.sort();
    let mut want_sorted = want.clone();
    want_sorted.sort();
    let user_classes: Vec<&str> = user.classes.iter().copied().collect();
    if got_sorted != want_sorted || user_classes != ["zenohd"] {
        ok = false;
        let reprs = |items: &[(String, Vec<&str>)]| {
            repr_dict(
                &items
                    .iter()
                    .map(|(k, v)| (k.clone(), py_str_list(v)))
                    .collect::<Vec<_>>(),
            )
        };
        report.err(format!(
            "SELFTEST sibling imports: file {}, tests {}; expected [zenohd], {}",
            sorted_classes(&user.classes),
            reprs(&got),
            reprs(&want)
        ));
    }
    let shadow = scan_file(
        "fixture/shadow.rs",
        SELFTEST_SHADOW,
        &by_helper,
        &pkgs_by_helper,
    );
    let read: Vec<(String, String)> = shadow
        .tests
        .iter()
        .map(|t| {
            (
                t.name.clone(),
                format!(
                    "({}, {})",
                    sorted_classes(&t.classes),
                    py_bool(t.spawns_external)
                ),
            )
        })
        .collect();
    let want_read = vec![
        (
            "a_local_named_like_a_method".to_string(),
            "([], False)".to_string(),
        ),
        (
            "the_method_itself".to_string(),
            "(['zenohd'], True)".to_string(),
        ),
    ];
    let mut read_sorted = read.clone();
    read_sorted.sort();
    if read_sorted != want_read {
        ok = false;
        report.err(format!(
            "SELFTEST shadowing: {}; expected {}",
            repr_dict(&read),
            repr_dict(&want_read)
        ));
    }
    let alone = scan_file(
        "fixture/user.rs",
        SELFTEST_IMPORTER,
        &by_helper,
        &pkgs_by_helper,
    );
    if !alone.classes.is_empty() || alone.tests.iter().any(|t| !t.classes.is_empty()) {
        ok = false;
        report.err(format!(
            "SELFTEST CONTROL sibling imports: the importing file reaches {} by \
             itself, so the fixture no longer covers the defect",
            sorted_classes(&alone.classes)
        ));
    }

    // Red if the crate imported under another name is not read as the crate, or if a local of
    // that name is read as a call of it.
    let alias = scan_file(
        "fixture/alias.rs",
        SELFTEST_ALIAS,
        &by_helper,
        &pkgs_by_helper,
    );
    let mut got_alias: Vec<(String, String)> = alias
        .tests
        .iter()
        .map(|t| (t.name.clone(), sorted_classes(&t.classes)))
        .collect();
    got_alias.sort();
    let want_alias = vec![
        ("a_local_named_like_the_alias".to_string(), "[]".to_string()),
        ("through_the_alias".to_string(), "['codec']".to_string()),
    ];
    if got_alias != want_alias || SELFTEST_ALIAS.contains(&format!("{PICO_FFI_CRATE}::")) {
        ok = false;
        report.err(format!(
            "SELFTEST an aliased import of the linked library: {}; expected {}",
            repr_dict(&got_alias),
            repr_dict(&want_alias)
        ));
    }

    // Red if a module its parent puts elsewhere by `#[path]` is not followed there, whichever of
    // `mod.rs` and `main.rs` declares it, if a commented-out attribute is read as one, or if a
    // path with no file behind it is passed over for the file beside it.
    let stated = "#[path = \"../elsewhere/sib.rs\"]\n#[allow(dead_code)]\npub(crate) mod sib;\n";
    let user_path = "fixture/files/user.rs";
    for parent in ["fixture/files/mod.rs", "fixture/files/main.rs"] {
        let declares = format!("mod user;\n{stated}");
        let elsewhere = Corpus::in_memory([
            (parent, declares.as_str()),
            ("fixture/elsewhere/sib.rs", SELFTEST_SIBLING),
            (user_path, SELFTEST_IMPORTER),
        ]);
        let scanned = scan_files(
            &elsewhere,
            &[user_path.to_string()],
            &by_helper,
            &pkgs_by_helper,
        )?;
        let mut got: Vec<(String, Vec<&str>)> = scanned[0]
            .tests
            .iter()
            .map(|t| (t.name.clone(), t.classes.iter().copied().collect()))
            .collect();
        got.sort();
        if got != want_sorted {
            ok = false;
            report.err(format!(
                "SELFTEST a module at a path {} states: {got:?}; expected {want_sorted:?}",
                py::basename(parent)
            ));
        }
    }
    let commented = format!("// {}", stated.replace('\n', "\n// "));
    let gone = stated.replace("elsewhere/", "gone/");
    for (what, declares, refused) in [
        ("a commented-out path", commented.as_str(), false),
        ("a path with no file", gone.as_str(), true),
    ] {
        let beside = Corpus::in_memory([
            ("fixture/files/mod.rs", declares),
            ("fixture/files/sib.rs", "pub fn nothing_here() {}\n"),
            (user_path, SELFTEST_IMPORTER),
        ]);
        let read = sibling_path(&beside, user_path, "super", "sib");
        let held = match &read {
            Ok(path) => !refused && path == "fixture/files/sib.rs",
            Err(why) => refused && why.contains("no file is there"),
        };
        if !held {
            ok = false;
            report.err(format!("SELFTEST {what}: read as {read:?}"));
        }
    }

    // Red if `use crate::<module>` is not followed to the module beside its test target's
    // main.rs. The CONTROL is the importing file read alone, which must drive no wz binary.
    let target = Corpus::in_memory([
        ("fixture/tests/it_fixture/main.rs", SELFTEST_TARGET_MAIN),
        ("fixture/tests/it_fixture/drop.rs", SELFTEST_TARGET_MODULE),
        (
            "fixture/tests/it_fixture/files/user.rs",
            SELFTEST_TARGET_USER,
        ),
    ]);
    let target_paths = [
        "fixture/tests/it_fixture/drop.rs".to_string(),
        "fixture/tests/it_fixture/files/user.rs".to_string(),
    ];
    let scanned = scan_files(&target, &target_paths, &by_helper, &pkgs_by_helper)?;
    let user = scanned
        .iter()
        .find(|c| py::basename(&c.path) == "user.rs")
        .expect("the importing fixture is scanned");
    let mut got_target: Vec<(String, String)> = user
        .tests
        .iter()
        .map(|t| (t.name.clone(), py_bool(t.spawns_external).to_string()))
        .collect();
    got_target.sort();
    let want_target = vec![
        ("through_nothing_there".to_string(), "False".to_string()),
        ("through_the_root".to_string(), "True".to_string()),
    ];
    if user.binaries != ["wz-capi-pico"] || got_target != want_target {
        ok = false;
        report.err(format!(
            "SELFTEST a module of the test target's root: binaries {}, tests {}; \
             expected ['wz-capi-pico'], {}",
            py_str_list(&user.binaries),
            repr_dict(&got_target),
            repr_dict(&want_target)
        ));
    }
    let alone = scan_file(
        "fixture/tests/it_fixture/files/user.rs",
        SELFTEST_TARGET_USER,
        &by_helper,
        &pkgs_by_helper,
    );
    if alone.binaries != [IN_PROCESS_PKG] {
        ok = false;
        report.err(
            "SELFTEST CONTROL a module of the test target's root: the importing file \
             drives a wz binary by itself, so the fixture no longer covers the defect",
        );
    }

    for name in SELFTEST_LINE_BLIND {
        let reason = SELFTEST_EXPECTED
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, r)| *r)
            .expect("a line-blind test has a reason");
        let readable = py::splitlines(SELFTEST_FIXTURE).iter().any(|ln| {
            LINE_IGNORE_RE
                .search(ln)
                .is_some_and(|m| m.g(1).contains(reason))
        });
        if readable {
            ok = false;
            report.err(format!(
                "SELFTEST CONTROL {name}: a line-oriented reader CAN read this \
                 reason, so the fixture no longer covers the defect"
            ));
        }
    }
    let mut kinds = KINDS.to_vec();
    kinds.sort();
    for kind in kinds {
        for (tail, partial) in [("", None), (" partial", Some("partial"))] {
            let line = format!("// wz-proves: some-atom {kind}{tail}");
            let m = CLAIM_RE.match_(&line);
            let read = m.as_ref().map(|m| (m.g(2), m.get(3)));
            if read != Some((kind, partial)) {
                ok = false;
                let shown = read.map_or_else(
                    || "None".to_string(),
                    |(k, p)| format!("({}, {})", py::py_repr_str(k), repr_opt(p)),
                );
                report.err(format!(
                    "SELFTEST claim grammar: `{kind}{tail}` read as {shown}"
                ));
            }
        }
    }
    if CLAIM_RE
        .match_("// wz-proves: some-atom wz->nowhere")
        .is_some()
    {
        ok = false;
        report.err("SELFTEST claim grammar: a kind outside KINDS was accepted");
    }
    if ok {
        report.out(format!(
            "crossimpl_corpus selftest: {} reason shape(s) read, {} of them \
             invisible to a line-oriented reader; {} claim kind(s) read whole",
            SELFTEST_EXPECTED.len(),
            SELFTEST_LINE_BLIND.len(),
            KINDS.len()
        ));
    } else {
        report.code = 1;
    }
    Ok(report)
}

/// The listing modes, in the order the script prints them.
fn listings(corpus: &Corpus, files: &[CorpusFile], given: &[&str]) -> Result<Report, String> {
    let mut report = Report::default();
    if given.contains(&"--list-ignore-reasons") {
        for cf in files {
            for t in &cf.tests {
                if let Some(reason) = &t.ignore_reason {
                    report.out(format!("{}\t{}\t{}\t{reason}", cf.path, t.line, t.name));
                }
            }
        }
    }
    if given.contains(&"--count-reasons") {
        let owner_re = Re::new(r"Layer\s+([A-Za-z0-9]+)\s+runs via", pyre::NONE);
        let wide_re = Re::new(r"Layer\s+([A-Za-z0-9]+)", pyre::NONE);
        let (mut tests, mut reasons, mut line_only, mut bare, mut owned, mut mentions) =
            (0, 0, 0, 0, 0, 0);
        let mut distinct: BTreeSet<&str> = BTreeSet::new();
        for cf in files {
            let raw = match corpus.text(&cf.path) {
                Ok(Some(raw)) => raw,
                Ok(None) => return Err(format!("crossimpl_corpus: {} is missing", cf.path)),
                Err(e) => return Err(format!("crossimpl_corpus: {}: {e}", cf.path)),
            };
            let raw_lines = py::splitlines(raw);
            for t in &cf.tests {
                tests += 1;
                let Some(reason) = &t.ignore_reason else {
                    bare += usize::from(t.has_ignore);
                    continue;
                };
                reasons += 1;
                distinct.insert(reason);
                if owner_re.search(reason).is_some() {
                    owned += 1;
                }
                if wide_re.search(reason).is_some() {
                    mentions += 1;
                }
                let window = &raw_lines
                    [(t.line - 1).min(raw_lines.len())..(t.line + 4).min(raw_lines.len())];
                if window.iter().any(|ln| LINE_IGNORE_RE.search(ln).is_some()) {
                    line_only += 1;
                }
            }
        }
        report.out(format!(
            "tests={tests} ignore_with_reason={reasons} readable_line_wise={line_only} \
             continuation_only={} bare_ignore={bare}",
            reasons - line_only
        ));
        report.out(format!(
            "distinct_reasons={} mention_a_layer={mentions} declare_an_owner={owned} \
             would_be_invented={}",
            distinct.len(),
            mentions - owned
        ));
    }
    if given.contains(&"--list-spawn") {
        for cf in files.iter().filter(|cf| cf.spawns_external) {
            report.out(&cf.path);
        }
    }
    if given.contains(&"--list-spawn-tests") {
        for cf in files.iter().filter(|cf| cf.spawns_external) {
            for t in &cf.tests {
                report.out(format!(
                    "{}\t{}\t{}\t{}\t{}",
                    cf.path,
                    t.line,
                    t.name,
                    u8::from(t.spawns_external),
                    u8::from(t.has_ignore)
                ));
            }
        }
    }
    if given.contains(&"--list-corpus") {
        for cf in files.iter().filter(|cf| !cf.classes.is_empty()) {
            let classes: Vec<&str> = cf.classes.iter().copied().collect();
            report.out(format!("{}\t{}", cf.path, classes.join(",")));
        }
    }
    if given.contains(&"--list-claims") {
        for cf in files {
            for t in &cf.tests {
                for (atom, kind, partial) in &t.claims {
                    report.out(format!(
                        "{}\t{}\t{atom}\t{kind}\t{}",
                        cf.path,
                        t.name,
                        if *partial { "partial" } else { "full" }
                    ));
                }
            }
        }
    }
    Ok(report)
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--list-corpus"], "list_corpus").help("foreign-corpus files: <path>\\t<classes>"),
    Arg::flag(&["--list-spawn"], "list_spawn").help("files spawning an external binary (the coarse Q1)"),
    Arg::flag(&["--list-spawn-tests"], "list_spawn_tests").help("<path>\\t<line>\\t<fn>\\t<reaches>\\t<ignored> for every test in a spawn-class file (Layer C0 predicate, R2279)"),
    Arg::flag(&["--list-claims"], "list_claims").help("<path>\\t<fn>\\t<atom>\\t<kind>\\t<partial>"),
    Arg::flag(&["--list-ignore-reasons"], "list_ignore_reasons").help("<path>\\t<line>\\t<fn>\\t<reason> for every #[ignore] test that carries a reason, continuations joined (R2280)"),
    Arg::flag(&["--count-reasons"], "count_reasons").help("the reason census this module's header quotes: how many reasons exist and how many a LINE-oriented reader misses"),
    Arg::flag(&["--selftest"], "selftest").help("drive the reason reader over the shapes the old line-oriented one swallowed (R2280)"),
]);

/// The gate.
pub struct CrossimplCorpus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CrossimplCorpus;

impl Gate for CrossimplCorpus {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/crossimpl_corpus.py")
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

    /// The script has no `--check`: with no argument it scans the corpus and prints nothing.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        let given: Vec<&str> = CLI
            .args
            .iter()
            .filter(|arg| args.flag(arg.dest))
            .map(|arg| arg.flags[0])
            .collect();
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("crossimpl_corpus: {e}")),
        };
        scan_all(corpus)
            .and_then(|files| listings(corpus, &files, &given))
            .unwrap_or_else(Report::refused)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &[])
    }

    fn selftest(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => selftest(corpus).unwrap_or_else(Report::refused),
            Err(e) => Report::refused(format!("crossimpl_corpus: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        attribute_spans, helper_chunks, listings, scan_all, selftest, strip_code,
        unescape_rust_string, LIB_RS,
    };
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "crossimpl_corpus");
    }

    /// A harness library whose one helper reaches zenohd through a wrapper.
    const LIB: &str = "pub mod common {\n    pub fn spawn_zenohd() -> Child {\n        let bin = zenohd_binary();\n        start(bin)\n    }\n    pub fn start(bin: PathBuf) -> Child {\n        todo()\n    }\n}\n";

    #[test]
    fn crossimpl_corpus_selftest_reads_every_shape_and_holds_its_controls() {
        let corpus = Corpus::in_memory([(LIB_RS, LIB)]);
        let report = selftest(&corpus).unwrap();
        assert_eq!(report.stderr, "");
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "crossimpl_corpus selftest: 9 reason shape(s) read, 3 of them invisible to a \
             line-oriented reader; 11 claim kind(s) read whole\n"
        );
    }

    /// The runs of the demo's two engines hold their binary's resolver so. Red when a resolver a
    /// constant holds is reached by nothing that names the constant, or is credited to the
    /// function written before it.
    #[test]
    fn crossimpl_corpus_reaches_through_a_constant_that_holds_a_resolver() {
        let lib = "pub mod common {\n    pub fn demo() -> PathBuf {\n        root()\n    }\n\n    fn before() -> u8 {\n        0\n    }\n\n    pub const RUN: Run = Run {\n        demo: demo,\n        args: [0; 2],\n    };\n    const SIZES: [u8; 2] = [1; 2];\n}\n";
        let corpus = Corpus::in_memory([(LIB_RS, lib)]);
        let chunks = helper_chunks(&corpus).unwrap();
        let names: Vec<&str> = chunks.keys().map(String::as_str).collect();
        assert_eq!(names, ["RUN", "SIZES", "before", "demo"]);
        assert!(chunks["RUN"].contains("demo: demo"));
        assert!(!chunks["before"].contains("demo"), "{}", chunks["before"]);
    }

    /// A test that starts the conformance suite's upper testers through a sibling module reaches
    /// an implementation of upstream's and spawns; one of the same file that does not, neither.
    /// Red if the suite's register is no root, or is one of every test of a file that names it.
    #[test]
    fn crossimpl_corpus_reaches_upstream_through_the_suites_upper_testers() {
        let holds = "use wz_conformance_suite::upper::UpperTesterFile;\npub fn holds() { let file = UpperTesterFile::committed(); }\n";
        let test = "use super::upper::holds;\n#[test]\n#[ignore = \"links a library\"]\nfn a() { holds(); }\n\n#[test]\nfn b() {}\n";
        let corpus = Corpus::in_memory([
            (LIB_RS, LIB),
            (
                "crates/wz-integration-tests/tests/it/main.rs",
                "mod files;\n",
            ),
            ("crates/wz-integration-tests/tests/it/files/upper.rs", holds),
            ("crates/wz-integration-tests/tests/it/files/t.rs", test),
        ]);
        let files = scan_all(&corpus).unwrap();
        let of = files.iter().find(|f| f.path.ends_with("t.rs")).unwrap();
        let read: Vec<_> = of
            .tests
            .iter()
            .map(|t| (t.name.as_str(), t.classes.len(), t.spawns_external))
            .collect();
        assert_eq!(read, [("a", 1, true), ("b", 0, false)]);
        assert!(of.classes.contains("upper-tester"));
    }

    #[test]
    fn crossimpl_corpus_refuses_a_harness_with_no_helper() {
        let corpus = Corpus::in_memory([(LIB_RS, "pub fn alone() {}\n")]);
        let refusal = selftest(&corpus).unwrap_err();
        assert!(refusal.starts_with("crossimpl_corpus: resolved NO harness helpers from"));
    }

    #[test]
    fn crossimpl_corpus_strips_comments_strings_and_chars_but_not_lifetimes() {
        let src = "let a = \"x // y\"; // z\nlet b = r#\"q\"#; /* c /* d */ e */ f('x', &'a s)\n";
        let code = strip_code(src);
        assert_eq!(code.lines().count(), 2);
        assert_eq!(code.len(), src.len());
        assert!(!code.contains("x // y") && !code.contains("// z"));
        assert!(!code.contains("\"q\"") && !code.contains("e */"));
        assert!(code.contains("&'a s") && code.contains(" f(") && !code.contains("'x'"));
        assert_eq!(strip_code("\u{e9}//\u{e9}\n"), "\u{e9}   \n");
    }

    #[test]
    fn crossimpl_corpus_joins_a_continued_reason_as_rustc_does() {
        assert_eq!(
            unescape_rust_string("a; \\\n      b \\\"q\\\" \\u"),
            "a; b \"q\" u"
        );
        let spans = attribute_spans("#[ignore = \"\n  \"]\n#[test]\n");
        assert_eq!(spans.into_iter().collect::<Vec<_>>(), [(0, 1), (2, 2)]);
    }

    #[test]
    fn crossimpl_corpus_lists_the_corpus_spawns_and_claims() {
        let test = "// wz-proves: atom-a wz->zenohd\n#[test]\n#[ignore = \"needs \\\n    zenohd; Layer E runs via --ignored\"]\nfn a() { let _ = spawn_zenohd(); }\n\n#[test]\nfn b() {}\n";
        let corpus = Corpus::in_memory([
            (LIB_RS, LIB),
            ("crates/wz-integration-tests/tests/t.rs", test),
        ]);
        let files = scan_all(&corpus).unwrap();
        let given = [
            "--list-ignore-reasons",
            "--count-reasons",
            "--list-spawn-tests",
            "--list-corpus",
            "--list-claims",
        ];
        let report = listings(&corpus, &files, &given).unwrap();
        let path = "crates/wz-integration-tests/tests/t.rs";
        assert_eq!(
            report.stdout,
            format!(
                "{path}\t2\ta\tneeds zenohd; Layer E runs via --ignored\n\
                 tests=2 ignore_with_reason=1 readable_line_wise=0 continuation_only=1 bare_ignore=0\n\
                 distinct_reasons=1 mention_a_layer=1 declare_an_owner=1 would_be_invented=0\n\
                 {path}\t2\ta\t1\t1\n\
                 {path}\t7\tb\t0\t0\n\
                 {path}\tzenohd\n\
                 {path}\ta\tatom-a\twz->zenohd\tfull\n"
            )
        );
    }
}
