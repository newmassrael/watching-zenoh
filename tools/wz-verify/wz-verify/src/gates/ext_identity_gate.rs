// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ext-identity`: a reader tells an extension by its identity, not by its 4-bit id. Every
//! non-test read of an extension header's id field in a crate's `src` is classified, and no codec
//! chain names its entries by the id.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! ext_identity_gate`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A reader tells an extension by its identity (the id, the mandatory bit and the encoding
//! together, upstream's `iext::eid`), never by its 4-bit id, so that a look-alike is not taken for
//! the declared extension. A site is any non-test read of the 4-bit id field of an extension header
//! in a crate's `src`: the `.ext_id()` accessor, the `ext_id(..)` function, or a header masked with
//! the four-bit mask. A site not listed with the reason it may read the id alone is a finding.
//!
//! # Differences from the script
//!
//! 1. The population is what the corpus lists under `crates/` and `sources/` (README, case 12);
//!    Python reads `git ls-files -- crates sources`, tracked only.
//! 2. `NON_CODE` is a scanner that tries its five branches in their order: its raw-string
//!    branch closes on a backreference, which only the backtracking VM runs, and the script
//!    substitutes it over a whole file, where that VM has a backtrack limit and Python's none.
//! 3. A corpus that cannot be read prints the FAIL line and the corpus's error, exit 1, where
//!    Python's `git ls-files` raises.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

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

static RUST_SOURCE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^crates/[^/]+/src/.+\.rs$", pyre::NONE));
static SCXML_SOURCE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^sources/.+\.scxml$", pyre::NONE));

/// Python's `\w`, as `pyre` reads it.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && pyre::unicode_alnum(c))
}

/// A read of the 4-bit id field. The mask arm requires the masked operand to be a header, so a
/// nibble of some other byte (an IPv4 header length, a zid length) is not read as one.
static ID_READ: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?x)
    \.ext_id\(\)                                   # entry.ext_id()
  | (?<![\w.])(?:[\w:]+::)?ext_id\(                # ext_id(header), X::ext_id(e)
  | \w*header\w*(?:\(\))?\s*&\s*
      (?:0x0?[fF]\b|15\b|(?:EXT_)?ID_MASK\b)       # header & 0x0F
    ",
        pyre::NONE,
    )
});

/// An `entry-id` attribute that names the 4-bit id field of a chain's header.
static SCXML_ID_ENTRY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"entry-id\s*=\s*["'][^"']*\bext_id\b"#, pyre::NONE));

static FN_DECL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+(\w+)\s*[<(]", pyre::NONE));

/// A test-only item: `#[cfg(test)]`, `#[cfg(all(test, ..))]` or `#[test]`.
static TEST_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[(?:cfg\((?:all\()?\s*test\b|test\])", pyre::NONE));

/// A `#[cfg(test)] mod <name>;`, group 1 the module.
static TEST_MOD_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[cfg\((?:all\()?\s*test\b[^\]]*\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;",
        pyre::NONE,
    )
});

/// The end of the comment, string literal or char literal `NON_CODE` matches at `at`, its
/// branches tried in their order:
/// `//[^\n]*`, `/\*.*?\*/`, `(?<!\w)b?r(#*)".*?"\1`, `(?<!\w)b?"(?:\\.|[^"\\])*"` and
/// `'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^'\\\n])'`, with `.` taking a newline.
fn non_code_at(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    // The end of `tail`, a suffix of `text`, after `len` bytes of it.
    let end_in = |tail: &str, len: usize| text.len() - tail.len() + len;
    if rest.starts_with("//") {
        return Some(at + rest.find('\n').unwrap_or(rest.len()));
    }
    if let Some(body) = rest.strip_prefix("/*") {
        if let Some(k) = body.find("*/") {
            return Some(end_in(body, k + 2));
        }
    }
    let lead = usize::from(rest.starts_with('b'));
    if rest[lead..].starts_with(['r', '"']) && !text[..at].chars().next_back().is_some_and(is_word)
    {
        if let Some(after_r) = rest[lead..].strip_prefix('r') {
            let hashes = after_r.len() - after_r.trim_start_matches('#').len();
            if let Some(body) = after_r[hashes..].strip_prefix('"') {
                let close = format!("\"{}", &after_r[..hashes]);
                if let Some(k) = body.find(&close) {
                    return Some(end_in(body, k + close.len()));
                }
            }
        }
        if let Some(body) = rest[lead..].strip_prefix('"') {
            let mut chars = body.char_indices();
            while let Some((i, c)) = chars.next() {
                match c {
                    '"' => return Some(end_in(body, i + 1)),
                    '\\' if chars.next().is_none() => break,
                    _ => {}
                }
            }
        }
    }
    let body = rest.strip_prefix('\'')?;
    let closed = |len: usize| body[len..].starts_with('\'').then(|| end_in(body, len + 1));
    let first = body.chars().next()?;
    if first != '\\' {
        return if first == '\'' || first == '\n' {
            None
        } else {
            closed(first.len_utf8())
        };
    }
    let esc = &body[1..];
    let hex = |s: &str| s.bytes().take_while(u8::is_ascii_hexdigit).count();
    if let Some(digits) = esc.strip_prefix('x') {
        if hex(digits) >= 2 {
            if let Some(end) = closed(4) {
                return Some(end);
            }
        }
    }
    if let Some(digits) = esc.strip_prefix("u{") {
        let n = hex(digits);
        if n > 0 && digits[n..].starts_with('}') {
            if let Some(end) = closed(3 + n + 1) {
                return Some(end);
            }
        }
    }
    closed(1 + esc.chars().next()?.len_utf8())
}

static BRACE: LazyLock<Re> = LazyLock::new(|| Re::new(r"[{}]", pyre::NONE));
static XML_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"<!--.*?-->", pyre::S));

/// A site: its file and its enclosing function.
type Place = (&'static str, &'static str);
/// A site's class: its kind and why.
type Class = (&'static str, &'static str);

/// The classified sites, keyed by place.
const CLASSIFIED: &[(Place, Class)] = &[
    (
        ("crates/wz-session-core/src/auth_dispatch.rs", "find_method_sub_ext"),
        (
            "upstream-id",
            "the method sub-extensions inside the auth extension are demultiplexed by their 4-bit id upstream: `io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @ `.position(|x| x.id & iext::ID_MASK == $id)`",
        ),
    ),
    (
        ("crates/wz-session-core/src/dissect.rs", "walk_ext_entry_head"),
        ("renders", "the field layer reports the id column of a header as a field of its own"),
    ),
    (
        ("crates/wz-session-core/src/ext_header.rs", "lookalike_headers"),
        (
            "family",
            "builds every header that shares an id with an identity, the look-alike rows of the identity tests; it reads no chain",
        ),
    ),
    (
        ("crates/wz-session-core/src/passive.rs", "has_any_ext_id"),
        (
            "hint",
            "the observer's offered flags for auth, shared memory and multilink are advisories that the session MAY use the capability; the offer comes in two encodings for shared memory, and the flags read no body",
        ),
    ),
    (
        ("crates/wz-session-core/src/passive.rs", "extension"),
        (
            "hint",
            "the observer's account of where a handshake's shared memory stopped (`ShmHandshake`) finds the shared-memory entry of each of the four messages by its id on purpose: what it reports is the encoding the wire wrote, so that two releases whose encodings differ show as such instead of as an absent extension. It reads no body, and a look-alike of the same id can only make it report an entry that was carried",
        ),
    ),
    (
        ("crates/wz-session-core/src/ext_chain.rs", "id"),
        (
            "outbound",
            "the 4-bit id of a kind of extension this side stages (`StagedExt::id`), which names the place a stager writes on its own chain; no received extension is read",
        ),
    ),
    (
        ("crates/wz-session-core/src/ext_chain.rs", "stage"),
        (
            "outbound",
            "asserts that an entry a stager built for its own handshake chain carries the id of the place it is written to; no received extension is read",
        ),
    ),
    (
        ("crates/wz-session-core/src/ext_chain.rs", "stage_id_in_canonical_order"),
        (
            "outbound",
            "replaces the entry of one id on this side's own handshake chain and places it where upstream's encoder writes that field, in ascending id order: `commons/zenoh-codec/src/transport/init.rs` @ `// Extensions`",
        ),
    ),
    (
        ("crates/wz-session-core/src/ext_chain.rs", "canonical_position"),
        (
            "outbound",
            "finds the place of an id on this side's own staged chain, after every entry of a lower or equal id, the order upstream's Init and Open encoders write",
        ),
    ),
    (
        ("crates/wz-session-core/src/ext_chain.rs", "sort_into_canonical_order"),
        (
            "outbound",
            "sorts a chain this side hands over whole into the same ascending id order, so a seeded chain is written like a staged one",
        ),
    ),
    (
        ("crates/wz-session-core/src/session_actions.rs", "announce_patch"),
        (
            "outbound",
            "replaces the patch entry on this side's own InitSyn chain before the handshake sends anything, by the id as `stage_id_in_canonical_order` replaces an entry, so either form of the id goes; no received extension is read",
        ),
    ),
    (
        ("crates/wz-session-core/src/session_actions.rs", "staged_multilink_ext_count"),
        ("outbound", "counts the multilink entries this side staged for sending"),
    ),
    (
        ("crates/wz-zenoh-protocol/src/common/extension.rs", "mid"),
        (
            "upstream-id",
            "the zenoh family's own `iext::mid`, which IS upstream's accessor of the 4-bit id and reads no chain: `commons/zenoh-protocol/src/common/extension.rs` @ `pub const fn mid(header: u8) -> u8 {`",
        ),
    ),
];

const KINDS: [&str; 5] = ["upstream-id", "outbound", "renders", "family", "hint"];

const MIN_RUST_FILES: usize = 200;
const MIN_SCXML_FILES: usize = 20;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("judge this tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive fixtures"),
])
.description("extension identity gate");

type Files = BTreeMap<String, String>;
type Sites = BTreeMap<(String, String), Vec<usize>>;

fn blank(s: &str) -> String {
    s.chars().map(|c| if c == '\n' { c } else { ' ' }).collect()
}

/// Comments, string literals and char literals blanked, every newline kept.
fn blank_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while at < text.len() {
        match non_code_at(text, at) {
            Some(end) => {
                out.push_str(&text[copied..at]);
                out.push_str(&blank(&text[at..end]));
                copied = end;
                at = end;
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Every test-only item blanked, attribute through its matched closing brace.
fn strip_tests(text: &str) -> String {
    let mut pieces = String::with_capacity(text.len());
    let mut copied = 0;
    let mut pos = 0;
    loop {
        let Some(m) = TEST_ATTR.search_in(text, pos, text.len()) else {
            pieces.push_str(&text[copied..]);
            return pieces;
        };
        let (start, after) = (m.start(), m.end());
        let brace = text[after..].find('{').map(|k| k + after);
        let semi = text[after..].find(';').map(|k| k + after);
        let Some(brace) = brace.filter(|b| semi.is_none_or(|s| s >= *b)) else {
            pos = after;
            continue;
        };
        let mut depth = 0i64;
        let mut end = text.len();
        for b in BRACE.finditer(&text[brace..]) {
            depth += if b.whole() == "{" { 1 } else { -1 };
            if depth == 0 {
                end = brace + b.end();
                break;
            }
        }
        pieces.push_str(&text[copied..start]);
        pieces.push_str(&blank(&text[start..end]));
        copied = end;
        pos = copied;
    }
}

/// `PurePosixPath(rel)`'s parent and its suffix-less self.
fn module_dir(rel: &str) -> String {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    if matches!(name, "lib.rs" | "main.rs" | "mod.rs") {
        return dir.to_string();
    }
    let stem = match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => &name[..at],
        _ => name,
    };
    if dir.is_empty() {
        stem.to_string()
    } else {
        format!("{dir}/{stem}")
    }
}

fn join(dir: &str, leaf: &str) -> String {
    if dir.is_empty() || dir == "." {
        leaf.to_string()
    } else {
        format!("{dir}/{leaf}")
    }
}

/// The files that are test modules declared `#[cfg(test)] mod <name>;` by their parent.
fn test_files(files: &Files) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (rel, text) in files {
        if !text.contains("mod") {
            continue;
        }
        let here = module_dir(rel);
        for decl in TEST_MOD_DECL.finditer(text) {
            let name = decl.g(1);
            found.insert(join(&here, &format!("{name}.rs")));
            found.insert(join(&here, &format!("{name}/mod.rs")));
        }
    }
    found
}

/// Every non-test read of the id field, keyed by (file, function).
fn sites(files: &Files) -> Sites {
    let code_only: Files = files
        .iter()
        .map(|(rel, text)| (rel.clone(), blank_comments(text)))
        .collect();
    let skip = test_files(&code_only);
    let mut found = Sites::new();
    for (rel, text) in &code_only {
        if skip.contains(rel) || !ID_READ.is_match(text) {
            continue;
        }
        let mut current = "<module>".to_string();
        let stripped = strip_tests(text);
        for (n, code) in py::splitlines(&stripped).into_iter().enumerate() {
            if let Some(decl) = FN_DECL.search(code) {
                current = decl.g(1).to_string();
            }
            if current == "ext_id" || !ID_READ.is_match(code) {
                continue;
            }
            found
                .entry((rel.clone(), current.clone()))
                .or_default()
                .push(n + 1);
        }
    }
    found
}

fn scxml_findings(files: &Files) -> Vec<String> {
    let mut found = Vec::new();
    for (rel, text) in files {
        for (n, line) in py::splitlines(text).into_iter().enumerate() {
            if SCXML_ID_ENTRY.is_match(line) {
                found.push(format!("{rel}:{}: {}", n + 1, py::strip(line)));
            }
        }
    }
    found
}

/// `<!-- .. -->` spans blanked, lines kept.
fn strip_xml_comments(text: &str) -> String {
    XML_COMMENT.sub(text, |m| blank(m.whole()))
}

fn classified() -> BTreeMap<(String, String), (&'static str, &'static str)> {
    CLASSIFIED
        .iter()
        .map(|((file, func), row)| ((file.to_string(), func.to_string()), *row))
        .collect()
}

fn judge(rust: &Files, scxml: &Files, found: Option<&Sites>) -> Vec<String> {
    let mut errors = Vec::new();
    if rust.len() < MIN_RUST_FILES || scxml.len() < MIN_SCXML_FILES {
        errors.push(format!(
            "read {} crate source file(s) and {} SCXML file(s), fewer than the \
             {MIN_RUST_FILES} / {MIN_SCXML_FILES} this tree has: a gate that found nothing to \
             judge must not report OK",
            rust.len(),
            scxml.len()
        ));
        return errors;
    }
    let derived;
    let found = match found {
        Some(found) => found,
        None => {
            derived = sites(rust);
            &derived
        }
    };
    let table = classified();
    for (key, lines) in found {
        if !table.contains_key(key) {
            errors.push(format!(
                "{}:{} (fn {}): reads an extension's 4-bit id; tell the extension by its \
                 identity (`ext_eid` against an identity constant, or `ext_view::last_by_eid`), \
                 or classify the site here with the upstream rule it follows",
                key.0, lines[0], key.1
            ));
        }
    }
    for (key, (kind, _)) in &table {
        if !KINDS.contains(kind) {
            errors.push(format!(
                "{} (fn {}): unknown kind {}",
                key.0,
                key.1,
                py_str(kind)
            ));
        }
        if !found.contains_key(key) {
            errors.push(format!(
                "{} (fn {}): classified as {} but reads no id any more; remove its row",
                key.0,
                key.1,
                py_str(kind)
            ));
        }
    }
    let stripped: Files = scxml
        .iter()
        .map(|(rel, text)| (rel.clone(), strip_xml_comments(text)))
        .collect();
    for finding in scxml_findings(&stripped) {
        errors.push(format!(
            "{finding}: a codec chain names its entries by the 4-bit id; name the whole header \
             without its chain flag (entry-id=\"header\" entry-id-except=\"header.Z\"), or nothing"
        ));
    }
    errors
}

/// The crate sources and the SCXML sources, as `read_text(errors="replace")` reads them.
fn tracked(corpus: &Corpus) -> (Files, Files) {
    let mut rust = Files::new();
    let mut scxml = Files::new();
    for (rel, entry) in corpus.entries_in(&["crates/*/src/**/*.rs", "sources/**/*.scxml"]) {
        if !entry.is_blob() {
            continue;
        }
        let into = if RUST_SOURCE.match_(rel).is_some() {
            &mut rust
        } else if SCXML_SOURCE.match_(rel).is_some() {
            &mut scxml
        } else {
            continue;
        };
        if let Some(Ok(text)) = corpus.file(rel).map(|f| f.text()) {
            into.insert(rel.clone(), py::universal_newlines(text));
        }
    }
    (rust, scxml)
}

fn check(cx: &Context) -> Report {
    match cx.corpus() {
        Ok(corpus) => check_corpus(corpus),
        Err(e) => Report::refused(format!("ext-identity gate: FAIL\n  {e}")),
    }
}

fn check_corpus(corpus: &Corpus) -> Report {
    let (rust, scxml) = tracked(corpus);
    let found = sites(&rust);
    let errors = judge(&rust, &scxml, Some(&found));
    let mut report = Report::default();
    if !errors.is_empty() {
        report.err("ext-identity gate: FAIL");
        for e in errors {
            report.err(format!("  {e}"));
        }
        report.code = 1;
        return report;
    }
    let n_sites: usize = found.values().map(Vec::len).sum();
    report.out(format!(
        "ext-identity gate: OK ({} crate source file(s), {} SCXML file(s); {n_sites} read(s) of \
         the 4-bit id in {} classified function(s), none in a codec chain)",
        rust.len(),
        scxml.len(),
        CLASSIFIED.len()
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

fn classified_files(rows: &[(&str, &str)]) -> Files {
    let mut files = Files::new();
    for (rel, func) in rows {
        files
            .entry(rel.to_string())
            .or_default()
            .push_str(&format!("fn {func}() {{ let _ = e.ext_id() == 3; }}\n"));
    }
    files
}

fn rows() -> Vec<(&'static str, &'static str)> {
    CLASSIFIED.iter().map(|(key, _)| *key).collect()
}

fn fixture_run(
    extra_rust: &[(&str, &str)],
    extra_scxml: &[(&str, &str)],
    base: Option<Files>,
) -> Vec<String> {
    let mut rust: Files = (0..MIN_RUST_FILES)
        .map(|i| (format!("crates/x/src/f{i}.rs"), "fn f() {}\n".to_string()))
        .collect();
    rust.extend(base.unwrap_or_else(|| classified_files(&rows())));
    rust.extend(
        extra_rust
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    let mut scxml: Files = (0..MIN_SCXML_FILES)
        .map(|i| (format!("sources/c{i}.scxml"), "<scxml/>\n".to_string()))
        .collect();
    scxml.extend(
        extra_scxml
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    judge(&rust, &scxml, None)
}

const RED: [(&str, &str); 7] = [
    (
        "method compare",
        "fn read(e: &E) -> bool { e.ext_id() == 0x03 }\n",
    ),
    (
        "free fn compare",
        "fn read(h: u8) -> bool { crate::ext_header::ext_id(h) != 5 }\n",
    ),
    (
        "trait path",
        "fn read(e: &E) -> bool { ExtEntryView::ext_id(e) == ID }\n",
    ),
    (
        "mask",
        "fn read(e: &E) -> bool { e.header & 0x0F != 0x03 }\n",
    ),
    (
        "named mask",
        "fn read(h: u8) -> u8 { ext_header & ID_MASK }\n",
    ),
    (
        "read then compare",
        "fn read(e: &E) -> bool {\n    let id = e.ext_id();\n    id == 3\n}\n",
    ),
    (
        "prose test attribute",
        "/// every `#[test]` in a file\nfn read(e: &E) -> bool { e.ext_id() == 3 }\n",
    ),
];

const GREEN: [(&str, &str); 2] = [
    (
        "crates/a/src/ok.rs",
        concat!(
            "pub fn ext_id(header: u8) -> u8 { header & 0x0F }\n",
            "fn read(e: &E) -> bool { ext_eid(e.header) == 0x43 }\n",
            "// a comment naming e.ext_id() == 3 is prose\n",
            "fn ihl(b: u8) -> usize { (b & 0x0F) as usize }\n",
            "#[cfg(test)]\nmod tests {\n    fn t(e: &E) { assert_eq!(e.ext_id(), 3); }\n}\n",
            "#[cfg(all(test, feature = \"x\"))]\nmod more { fn t(e: &E) { e.ext_id(); } }\n",
            "#[cfg(test)]\nmod split;\n",
        ),
    ),
    (
        "crates/a/src/ok/split.rs",
        "fn t(e: &E) { assert_eq!(e.ext_id(), 3); }\n",
    ),
];

const GREEN_SCXML: [(&str, &str); 1] = [(
    "sources/p.scxml",
    concat!(
        "<!-- the chain named the 4-bit id (`entry-id=\"header.ext_id\"`) -->\n",
        "<sce:tlv-chain entry-id=\"header\" entry-id-except=\"header.Z\"/>\n",
    ),
)];

fn red_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (name, text) in RED {
        if fixture_run(&[("crates/a/src/r.rs", text)], &[], None).is_empty() {
            failures.push(format!("RED case {} passed", py_str(name)));
        }
    }
    let scxml = [(
        "sources/q.scxml",
        "<sce:tlv-chain entry-id=\"header.ext_id\"/>\n",
    )];
    if fixture_run(&[], &scxml, None).is_empty() {
        failures.push("RED case 'scxml id entry' passed".to_string());
    }
    let mut stale = classified_files(&rows()[1..]);
    let first_file = CLASSIFIED[0].0 .0;
    stale
        .entry(first_file.to_string())
        .or_default()
        .push_str("fn other() {}\n");
    if fixture_run(&[], &[], Some(stale)).is_empty() {
        failures.push("RED case 'stale classification' passed".to_string());
    }
    if judge(&Files::new(), &Files::new(), None).is_empty() {
        failures.push("RED case 'empty population' passed".to_string());
    }
    failures
}

fn green_failures() -> Vec<String> {
    let errors = fixture_run(&GREEN, &GREEN_SCXML, None);
    if errors.is_empty() {
        Vec::new()
    } else {
        let shown: Vec<String> = errors.iter().map(|e| py_str(e)).collect();
        vec![format!("GREEN case reddened: [{}]", shown.join(", "))]
    }
}

fn selftest() -> Report {
    let mut failures = red_failures();
    failures.extend(green_failures());
    let mut report = Report::default();
    if !failures.is_empty() {
        report.err("ext-identity gate selftest: FAIL");
        for f in failures {
            report.err(format!("  {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "ext-identity gate selftest: OK ({} red case(s) red, 1 green case green)",
        RED.len() + 3
    ));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ExtIdentity;

/// The gate.
pub struct ExtIdentity;

impl Gate for ExtIdentity {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ext_identity_gate")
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

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("check") == args.flag("selftest") {
            return CLI
                .error(prog, "pass exactly one of --check / --selftest")
                .into();
        }
        if args.flag("selftest") {
            selftest()
        } else {
            check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "ext_identity_gate");
    }

    #[test]
    fn ext_identity_reds_every_red_case() {
        assert_eq!(red_failures(), Vec::<String>::new());
    }

    #[test]
    fn ext_identity_passes_the_green_case() {
        assert_eq!(green_failures(), Vec::<String>::new());
    }

    #[test]
    fn ext_identity_selftest_reports_its_counts() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "ext-identity gate selftest: OK (10 red case(s) red, 1 green case green)\n"
        );
    }

    #[test]
    fn ext_identity_blanks_comments_and_literals_in_place() {
        let text = "let s = \"a // b\"; // c\nlet c = '}'; let l: &'a u8;\n";
        let blanked = blank_comments(text);
        assert_eq!(blanked.len(), text.len());
        assert_eq!(
            blanked,
            "let s =         ;     \nlet c =    ; let l: &'a u8;\n"
        );
        assert_eq!(blank_comments("r#\"x\"# y"), "       y");
        assert_eq!(module_dir("crates/a/src/lib.rs"), "crates/a/src");
        assert_eq!(module_dir("crates/a/src/ok.rs"), "crates/a/src/ok");
    }

    /// A file this long is past the backtracking VM's limit for a search that runs there: its
    /// reads, its comments and its test modules are found without it.
    #[test]
    fn ext_identity_reads_a_large_file_to_its_end() {
        let filler =
            "    let header_bytes_of_this_frame = frame_header_length + 1;\n".repeat(20_000);
        let text = format!(
            "fn filler() {{\n{filler}}}\nfn walk(e: &E) -> u8 {{\n    \
             // a comment naming e.ext_id() is prose\n    e.ext_id()\n}}\n\
             #[cfg(test)]\nmod tests {{\n    fn t(e: &E) {{ e.ext_id(); }}\n}}\n"
        );
        assert!(text.len() > 1_000_000);
        let rel = "crates/a/src/big.rs".to_string();
        let found = sites(&Files::from([(rel.clone(), text)]));
        assert_eq!(
            found,
            Sites::from([((rel, "walk".to_string()), vec![20_005])])
        );
    }

    #[test]
    fn ext_identity_check_names_what_it_fails_on() {
        let corpus = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let report = check_corpus(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "ext-identity gate: FAIL\n  read 1 crate source file(s) and 0 SCXML file(s), fewer \
             than the 200 / 20 this tree has: a gate that found nothing to judge must not report \
             OK\n"
        );
        let mut files: Vec<(String, String)> = (0..MIN_RUST_FILES)
            .map(|i| (format!("crates/x/src/f{i}.rs"), "fn f() {}\n".to_string()))
            .collect();
        files.extend(
            (0..MIN_SCXML_FILES).map(|i| (format!("sources/c{i}.scxml"), "<scxml/>\n".to_string())),
        );
        let report = check_corpus(&Corpus::in_memory(files));
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stderr.lines().collect();
        assert_eq!(lines.len(), 1 + CLASSIFIED.len(), "{}", report.stderr);
        assert_eq!(lines[0], "ext-identity gate: FAIL");
        assert!(lines[1..]
            .iter()
            .all(|line| line.starts_with("  ")
                && line.ends_with("reads no id any more; remove its row")));
        assert!(report.stdout.is_empty());
    }

    #[test]
    fn ext_identity_holds_each_boundary_python_holds() {
        assert!(ID_READ.is_match("e.ext_id()"));
        assert!(ID_READ.is_match("a::ext_id(h)"));
        assert!(!ID_READ.is_match("a.ext_id(h)"));
        assert!(!ID_READ.is_match("next_id(h)"));
        assert!(ID_READ.is_match("header & 0xF"));
        assert!(ID_READ.is_match("self.header() & EXT_ID_MASK;"));
        assert!(!ID_READ.is_match("header & 0x0Fu8"));
        assert!(!ID_READ.is_match("header & 155"));
        let name = |line: &str| FN_DECL.search(line).map(|m| m.g(1).to_string());
        assert_eq!(name("pub fn walk<'a>(e: &'a E)"), Some("walk".to_string()));
        assert_eq!(name("xfn a("), None);
        assert!(SCXML_ID_ENTRY.is_match(r#"<c entry-id="header.ext_id"/>"#));
        assert!(SCXML_ID_ENTRY.is_match("<c entry-id = 'ext_id'/>"));
        assert!(!SCXML_ID_ENTRY.is_match(r#"<c entry-id="header.ext_ids"/>"#));
        assert!(!SCXML_ID_ENTRY.is_match(r#"<c entry-id="my_ext_id"/>"#));
        let parent = Files::from([(
            "crates/a/src/lib.rs".to_string(),
            "#[cfg(test)]\npub(crate) mod a;\n#[cfg(testing)] mod b;\n#[cfg(all(test, x))] mod c;\n"
                .to_string(),
        )]);
        assert_eq!(
            test_files(&parent),
            BTreeSet::from(
                [
                    "crates/a/src/a.rs",
                    "crates/a/src/a/mod.rs",
                    "crates/a/src/c.rs",
                    "crates/a/src/c/mod.rs"
                ]
                .map(String::from)
            )
        );
        assert_eq!(
            strip_tests("#[cfg(testing)]\nfn f() { 1 }\n#[test]\nfn g() { 2 }\n"),
            format!(
                "#[cfg(testing)]\nfn f() {{ 1 }}\n{}\n{}\n",
                " ".repeat(7),
                " ".repeat(12)
            )
        );
    }

    #[test]
    fn ext_identity_scans_comments_and_literals_in_the_branch_order() {
        assert_eq!(
            blank_comments("xr\"a // b\""),
            format!("xr\"a {}", " ".repeat(5))
        );
        assert_eq!(
            blank_comments("r##\"a\"#b\"## z"),
            format!("{} z", " ".repeat(11))
        );
        assert_eq!(
            blank_comments("b\"\\\"\" z"),
            format!("{} z", " ".repeat(5))
        );
        assert_eq!(
            blank_comments("'\\u{41}' '\\x41' 'a: x"),
            format!("{} {} 'a: x", " ".repeat(8), " ".repeat(6))
        );
        assert_eq!(blank_comments("'\\'' x"), format!("{} x", " ".repeat(4)));
        assert_eq!(blank_comments("'\u{e9}' z"), format!("{} z", " ".repeat(3)));
        assert_eq!(blank_comments("/* x"), "/* x");
        assert_eq!(
            blank_comments("/* \"q */ \"r\""),
            format!("{} {}", " ".repeat(8), " ".repeat(3))
        );
        assert_eq!(blank_comments("\"a\nb\" c"), "  \n   c");
    }

    #[test]
    fn ext_identity_wants_exactly_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = ExtIdentity.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report.stderr.ends_with(
            "wz-verify ext_identity_gate: error: pass exactly one of --check / --selftest\n"
        ));
    }
}
