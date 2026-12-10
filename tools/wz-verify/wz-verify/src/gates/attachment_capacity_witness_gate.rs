// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `attachment_capacity_witness_gate`: every attachment carrier the SSOT module declares has a
//! test that carries a payload over the heap-free capacity, and the Rust mirror of that capacity
//! agrees with the codec deployment.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! attachment_capacity_witness_gate`. It is the port of the script of the same name, whose output
//! it gave byte for byte; that script is deleted, and the rule is this file's. The scanner that
//! finds a `#[test]` body is the script's (comments and string literals blanked, char literals
//! not), kept as it was so that a body ends where it ended there.
//!
//! # The rule
//!
//! The attachment's inline capacity (the codec deployment's `codecs.ext_zbuf.capacity.value` in
//! `deploy/codec_node.yaml`) is advisory under `alloc`, and that is a claim about behaviour: every
//! attachment carrier must have a test that carries a payload over it. The carriers are derived
//! from the `pub const ATTACHMENT_EXT_ID_*` declarations of the attachment module, since each body
//! declares the extension at its own id and is emitted by its own builder; a witness is attributed
//! to a carrier by naming its constant or asserting its `ENC_ZBUF | id` header literal. The Rust
//! mirror of the capacity must equal the deployment's number, so a raised capacity cannot leave
//! every witness passing while witnessing nothing. Every anchor is a failure when absent, and an
//! empty carrier set is a failure.
//!
//! # Differences from the script
//!
//! 1. The Rust sources are the corpus's `.rs` files under `crates/`, in its sorted order; the
//!    script walks the directory with `rglob`, untracked files included, in the file system's
//!    order, which orders a carrier's witnesses differently from machine to machine.
//! 2. A file the gate reads and the tree does not hold is a refusal naming it, exit 1; the script
//!    ends with a `FileNotFoundError` traceback, exit 1.
//! 3. A number written with a leading zero where Python's `int(text, 0)` refuses it, or in
//!    digits other than ASCII, or past 128 bits, is a refusal naming it, exit 1; the script ends
//!    with a `ValueError` traceback, exit 1, or reads the other digits.
//! 4. A selftest arm whose grade refuses where the script's arm expected a verdict is a
//!    `SELFTEST FAIL` line; the script ends with the exception's traceback.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates", "deploy/codec_node.yaml"],
    env: &[],
    outside: &[],
};

const NODE_DEPLOYMENT: &str = "deploy/codec_node.yaml";
const NODE_CODEC: &str = "ext_zbuf";
const NODE_FIELD: &str = "value";
const ATTACHMENT_SSOT: &str = "crates/wz-session-core/src/attachment.rs";
/// Where the ids the carriers name are written as numbers.
const EXT_HEADER: &str = "crates/wz-session-core/src/ext_header.rs";
const QUERY_CAP_CONST_FILE: &str = "crates/wz-session-core/src/request_build.rs";
const QUERY_CAP_CONST: &str = "QUERY_EXT_ZBUF_MAX_LEN";

/// The ENC_ZBUF encoding marker the attachment ext header carries (`0b10 << 5`).
const ENC_ZBUF: u128 = 0x40;

static LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r"0x[0-9a-fA-F]+|\d+", pyre::NONE));
static BODY_EXT_ID_PATH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"crate::ext_header::body_ext_id::([A-Z_][A-Z0-9_]*)",
        pyre::NONE,
    )
});
static BODY_EXT_ID_MODULE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"pub mod body_ext_id\s*\{(.*?)\n\}", pyre::S));
static BODY_EXT_ID_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub const ([A-Z_][A-Z0-9_]*)\s*:\s*u8\s*=\s*(0x[0-9a-fA-F]+|\d+)\s*;",
        pyre::NONE,
    )
});
static CARRIER_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub const (ATTACHMENT_EXT_ID_[A-Z_]+)\s*:\s*u8\s*=\s*([^;]+);",
        pyre::NONE,
    )
});
static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[test\]", pyre::NONE));
static FN_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z0-9_]+)\s*\(", pyre::NONE));

/// An anchor this gate reads is missing or unreadable: never a pass.
#[derive(Debug, PartialEq, Eq)]
struct GateError(String);

/// Python's `int(text, 0)` over what `LITERAL` matched, or `int(text)` when `base0` is false.
fn py_int(text: &str, base0: bool) -> Result<u128, GateError> {
    let refused = || GateError(format!("`{text}` is not a number the gate can read"));
    if base0 {
        if let Some(hex) = text.strip_prefix("0x") {
            return u128::from_str_radix(hex, 16).map_err(|_| refused());
        }
        if text.len() > 1 && text.starts_with('0') && !text.bytes().all(|b| b == b'0') {
            return Err(refused());
        }
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(refused());
    }
    text.parse::<u128>().map_err(|_| refused())
}

/// The Node profile's inline capacity of the ext-zbuf body's `value` field, read by indentation
/// off the codec's own entry, so the same field name under a sibling codec is not taken instead.
fn node_capacity(deployment_text: &str) -> Result<u128, GateError> {
    let entry = Re::new(
        &format!(
            r"^  {}:[ \t]*\n((?:    .*\n|[ \t]*\n)*)",
            pyre::escape(NODE_CODEC)
        ),
        pyre::M,
    );
    let Some(entry) = entry.search(deployment_text) else {
        return Err(GateError(format!(
            "{NODE_DEPLOYMENT}: no `{NODE_CODEC}:` codec entry to read"
        )));
    };
    let capacity = Re::new(r"^    capacity:[ \t]*\n((?:      .*\n|[ \t]*\n)*)", pyre::M);
    let Some(capacity) = capacity.search(entry.g(1)) else {
        return Err(GateError(format!(
            "{NODE_DEPLOYMENT}: `{NODE_CODEC}` states no `capacity:`"
        )));
    };
    let field = Re::new(
        &format!(r"^      {}:[ \t]*(\d+)[ \t]*$", pyre::escape(NODE_FIELD)),
        pyre::M,
    );
    let Some(cap) = field.search(capacity.g(1)) else {
        return Err(GateError(format!(
            "{NODE_DEPLOYMENT}: `{NODE_CODEC}` holds no `{NODE_FIELD}` capacity \u{2014} the \
             capacity this gate grades has no source"
        )));
    };
    py_int(cap.g(1), false)
}

/// The literals of `ext_header.rs`'s `body_ext_id` module, by name.
fn body_ext_ids(ext_header_text: &str) -> Result<BTreeMap<String, u128>, GateError> {
    let mut table = BTreeMap::new();
    let Some(module) = BODY_EXT_ID_MODULE.search(ext_header_text) else {
        return Ok(table);
    };
    for m in BODY_EXT_ID_CONST.finditer(module.g(1)) {
        table.insert(m.g(1).to_string(), py_int(m.g(2), true)?);
    }
    Ok(table)
}

/// Every attachment carrier the SSOT declares, with its ext id, in the order first declared. A
/// value that is neither a literal nor a path into `body_ext_id` refuses: a value the gate
/// cannot read is not one it may skip, or the carrier would drop out of the population unseen.
fn carrier_ids(
    attachment_text: &str,
    ext_header_text: &str,
) -> Result<Vec<(String, u128)>, GateError> {
    let table = body_ext_ids(ext_header_text)?;
    let mut found: Vec<(String, u128)> = Vec::new();
    for m in CARRIER_CONST.finditer(attachment_text) {
        let name = m.g(1);
        let value = py::strip(m.g(2));
        let id = if LITERAL.fullmatch(value).is_some() {
            py_int(value, true)?
        } else {
            let Some(path) = BODY_EXT_ID_PATH.fullmatch(value) else {
                return Err(GateError(format!(
                    "{ATTACHMENT_SSOT}: `{name}` = `{value}` is neither a literal nor a \
                     `crate::ext_header::body_ext_id::*` path; the gate cannot read it"
                )));
            };
            let Some(id) = table.get(path.g(1)) else {
                return Err(GateError(format!(
                    "{ATTACHMENT_SSOT}: `{name}` names `body_ext_id::{}`, which {EXT_HEADER} \
                     does not declare as a literal",
                    path.g(1)
                )));
            };
            *id
        };
        match found.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = id,
            None => found.push((name.to_string(), id)),
        }
    }
    if found.is_empty() {
        return Err(GateError(format!(
            "{ATTACHMENT_SSOT}: no `pub const ATTACHMENT_EXT_ID_*` \u{2014} the carrier \
             population is empty, which is not a pass"
        )));
    }
    Ok(found)
}

fn rust_const_usize(text: &str, name: &str, place: &str) -> Result<u128, GateError> {
    let re = Re::new(
        &format!(
            r"pub const {}\s*:\s*usize\s*=\s*(\d+)\s*;",
            pyre::escape(name)
        ),
        pyre::NONE,
    );
    match re.search(text) {
        Some(m) => py_int(m.g(1), false),
        None => Err(GateError(format!(
            "{place}: no `pub const {name}: usize = \u{2026};` to read"
        ))),
    }
}

/// Comments and string literals blanked, one space a character and every newline kept, so that
/// a brace inside either cannot throw the brace matching.
fn strip_uninteresting(src: &[char]) -> Vec<char> {
    let mut out = src.to_vec();
    let n = src.len();
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| src.get(i + k) == Some(&c))
    };
    let mut i = 0;
    while i < n {
        let c = src[i];
        if c == '/' && i + 1 < n && src[i + 1] == '/' {
            while i < n && src[i] != '\n' {
                out[i] = ' ';
                i += 1;
            }
        } else if c == '/' && i + 1 < n && src[i + 1] == '*' {
            let mut depth = 1;
            out[i] = ' ';
            out[i + 1] = ' ';
            i += 2;
            while i < n && depth > 0 {
                if at(i, "/*") {
                    depth += 1;
                    out[i] = ' ';
                    out[i + 1] = ' ';
                    i += 2;
                } else if at(i, "*/") {
                    depth -= 1;
                    out[i] = ' ';
                    out[i + 1] = ' ';
                    i += 2;
                } else {
                    if src[i] != '\n' {
                        out[i] = ' ';
                    }
                    i += 1;
                }
            }
        } else if c == 'r' && i + 1 < n && (src[i + 1] == '#' || src[i + 1] == '"') {
            let mut j = i + 1;
            let mut hashes = 0;
            while j < n && src[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && src[j] == '"' {
                let close: String = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', hashes))
                    .collect();
                let width = close.chars().count();
                let end = (j + 1..n).find(|k| at(*k, &close)).map_or(n, |k| k + width);
                for k in i..end {
                    if src[k] != '\n' {
                        out[k] = ' ';
                    }
                }
                i = end;
            } else {
                i += 1;
            }
        } else if c == '"' {
            out[i] = ' ';
            i += 1;
            while i < n {
                if src[i] == '\\' {
                    out[i] = ' ';
                    if i + 1 < n && src[i + 1] != '\n' {
                        out[i + 1] = ' ';
                    }
                    i += 2;
                    continue;
                }
                if src[i] == '"' {
                    out[i] = ' ';
                    i += 1;
                    break;
                }
                if src[i] != '\n' {
                    out[i] = ' ';
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The name and the body (its braces included) of every `#[test]` function of one Rust file.
fn test_bodies(src: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = src.chars().collect();
    let blanked_chars = strip_uninteresting(&chars);
    let blanked: String = blanked_chars.iter().collect();
    // The byte offset in `blanked` of each character, and of its end.
    let mut offsets: Vec<usize> = blanked.char_indices().map(|(b, _)| b).collect();
    offsets.push(blanked.len());
    let char_at = |byte: usize| offsets.partition_point(|b| *b < byte);
    let n = chars.len();
    let mut bodies = Vec::new();
    for m in TEST_ATTR.finditer(&blanked) {
        let after = &blanked[m.end()..];
        let Some(fn_) = FN_NAME.search(after) else {
            continue;
        };
        let from = m.end() + fn_.end();
        let Some(rel) = blanked[from..].find('{') else {
            continue;
        };
        let open_brace = char_at(from + rel);
        let mut depth = 0i64;
        let mut i = open_brace;
        while i < n {
            if blanked_chars[i] == '{' {
                depth += 1;
            } else if blanked_chars[i] == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            i += 1;
        }
        let end = (i + 1).min(n);
        bodies.push((
            fn_.g(1).to_string(),
            chars[open_brace..end].iter().collect(),
        ));
    }
    bodies
}

/// The two forms of the claim that a payload exceeds the capacity: a comparison against the
/// Rust mirror, or against the capacity's literal value.
struct OverCapacity {
    mirror: Re,
    literal: Re,
}

impl OverCapacity {
    fn new(cap: u128) -> OverCapacity {
        OverCapacity {
            mirror: Re::new(&format!(r"\.len\(\)\s*>\s*{QUERY_CAP_CONST}\b"), pyre::NONE),
            literal: Re::new(&format!(r"\.len\(\)\s*>\s*{cap}\b"), pyre::NONE),
        }
    }

    fn asserted(&self, body: &str) -> bool {
        self.mirror.is_match(body) || self.literal.is_match(body)
    }
}

/// Each carrier's witnesses (`path::fn`), in the carriers' order.
fn witnesses(
    corpus: &Corpus,
    carriers: &[(String, u128)],
    cap: u128,
) -> Result<Vec<Vec<String>>, GateError> {
    if corpus.under("crates").is_empty() {
        return Err(GateError(
            "crates/: not a directory \u{2014} nothing to scan".to_string(),
        ));
    }
    let sources: Vec<_> = corpus
        .rust_sources("crates")
        .into_iter()
        .filter(|f| !format!("/{}", f.path()).contains("/target/"))
        .collect();
    if sources.is_empty() {
        return Err(GateError(
            "crates/: no Rust sources found \u{2014} an empty scan is not a pass".to_string(),
        ));
    }
    let over = OverCapacity::new(cap);
    let headers: Vec<Re> = carriers
        .iter()
        .map(|(_, id)| Re::new(&format!(r"(?i)0x{:02X}\b", ENC_ZBUF | id), pyre::NONE))
        .collect();
    let mut found = vec![Vec::new(); carriers.len()];
    for file in sources {
        let src = file
            .text()
            .map_err(|e| GateError(format!("{}: {e}", file.path())))?;
        let src = py::universal_newlines(src);
        // A file with no `#[test]` holds no witness; any narrower prefilter could hide one.
        if !src.contains("#[test]") {
            continue;
        }
        for (fn_name, body) in test_bodies(&src) {
            if !over.asserted(&body) {
                continue;
            }
            for (k, (name, _)) in carriers.iter().enumerate() {
                if body.contains(name.as_str()) || headers[k].is_match(&body) {
                    found[k].push(format!("{}::{fn_name}", file.path()));
                }
            }
        }
    }
    Ok(found)
}

fn read(corpus: &Corpus, path: &str) -> Result<String, GateError> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(GateError(format!("{path}: cannot be read"))),
        Err(e) => Err(GateError(format!("{path}: {e}"))),
    }
}

/// The failures, none when every carrier is witnessed and the mirror is bound; what the script
/// prints on the way goes to `report`.
fn grade(corpus: &Corpus, report: &mut Report) -> Result<Vec<String>, GateError> {
    let cap = node_capacity(&read(corpus, NODE_DEPLOYMENT)?)?;
    let ext_header = if corpus.file(EXT_HEADER).is_some() {
        read(corpus, EXT_HEADER)?
    } else {
        String::new()
    };
    let carriers = carrier_ids(&read(corpus, ATTACHMENT_SSOT)?, &ext_header)?;
    let mirror = rust_const_usize(
        &read(corpus, QUERY_CAP_CONST_FILE)?,
        QUERY_CAP_CONST,
        QUERY_CAP_CONST_FILE,
    )?;
    let mut failures = Vec::new();
    if mirror != cap {
        failures.push(format!(
            "{QUERY_CAP_CONST_FILE}: {QUERY_CAP_CONST} = {mirror} but {NODE_DEPLOYMENT} gives \
             `{NODE_CODEC}.{NODE_FIELD}` a capacity of {cap}. The Rust constant is a TRIPWIRE for \
             the codegen capacity, not a copy of it \u{2014} move both in one commit, and re-check \
             that every boundary witness still carries a payload longer than the new number."
        ));
    }
    let seen = witnesses(corpus, &carriers, cap)?;
    report.out(format!(
        "attachment capacity witness: cap={cap} from {NODE_DEPLOYMENT}; {} carrier(s) declared",
        carriers.len()
    ));
    let mut order: Vec<usize> = (0..carriers.len()).collect();
    order.sort_by_key(|k| carriers[*k].1);
    for k in order {
        let (name, ext_id) = &carriers[k];
        let hits = &seen[k];
        let mark = if hits.is_empty() { "GAP" } else { "OK " };
        report.out(format!(
            "  {mark} {name} (0x{ext_id:02X}) -> {} witness(es)",
            hits.len()
        ));
        for h in hits {
            report.out(format!("        {h}"));
        }
        if hits.is_empty() {
            failures.push(format!(
                "{name} (ext id 0x{ext_id:02X}) has NO over-capacity witness: no `#[test]` names \
                 it (or asserts its 0x{:02X} header) while asserting a payload longer than {cap}. \
                 Under `alloc` this carrier's attachment is supposed to be unbounded like \
                 zenoh's; nothing proves it.",
                ENC_ZBUF | ext_id
            ));
        }
    }
    Ok(failures)
}

/// A selftest tree: a deployment whose sibling codec holds the same field name first with
/// another number, two carriers by literal, and a test per id of `witness_ids`.
fn fixture(cap: u128, mirror: u128, witness_ids: &[u128]) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert(
        NODE_DEPLOYMENT.to_string(),
        format!(
            "# header prose: value: 7\ncodecs:\n  query_value_zbuf:\n    capacity:\n      value: \
             {}\n      slices: 4\n  {NODE_CODEC}:\n    capacity:\n      {NODE_FIELD}: {cap}\n  \
             query:\n    capacity:\n      parameters: 256\n",
            cap + 1
        ),
    );
    files.insert(
        ATTACHMENT_SSOT.to_string(),
        "pub const ATTACHMENT_EXT_ID_PUSH: u8 = 0x03;\npub const ATTACHMENT_EXT_ID_DEL: u8 = 0x02;\n"
            .to_string(),
    );
    let tests: Vec<String> = witness_ids
        .iter()
        .map(|i| {
            format!(
                "#[test]\nfn witness_{i:02x}() {{\n    // a body brace in a comment {{ and a string \
                 \"}}\"\n    assert!(big.len() > {mirror}, \"over capacity\");\n    assert_eq!(h & \
                 0x4F, 0x{:02X});\n}}\n",
                ENC_ZBUF | i
            )
        })
        .collect();
    files.insert(
        QUERY_CAP_CONST_FILE.to_string(),
        format!(
            "pub const {QUERY_CAP_CONST}: usize = {mirror};\n{}",
            tests.join("\n")
        ),
    );
    files
}

const PATH_FORM_SSOT: &str = "pub const ATTACHMENT_EXT_ID_PUSH: u8 = crate::ext_header::body_ext_id::PUT_ATTACHMENT;\npub const ATTACHMENT_EXT_ID_DEL: u8 = crate::ext_header::body_ext_id::DEL_ATTACHMENT;\n";
const PATH_FORM_EXT_HEADER: &str = "pub mod body_ext_id {\n    pub const PUT_ATTACHMENT: u8 = 0x03;\n    pub const DEL_ATTACHMENT: u8 = 0x02;\n}\n";

fn corpus_of(files: BTreeMap<String, String>) -> Corpus {
    Corpus::in_memory(files)
}

/// Grades one selftest tree; a refusal where the arm wanted a verdict is a failure line.
fn graded(
    files: BTreeMap<String, String>,
    arm: &str,
    report: &mut Report,
    ok: &mut bool,
) -> Option<Vec<String>> {
    match grade(&corpus_of(files), report) {
        Ok(fails) => Some(fails),
        Err(GateError(message)) => {
            report.out(format!("SELFTEST FAIL: the {arm} refused: {message}"));
            *ok = false;
            None
        }
    }
}

fn run_selftest() -> Report {
    let mut report = Report::default();
    let mut ok = true;

    // Every carrier witnessed and the mirror bound: PASS.
    if let Some(fails) = graded(
        fixture(32, 32, &[0x03, 0x02]),
        "green arm",
        &mut report,
        &mut ok,
    ) {
        if !fails.is_empty() {
            report.out(format!(
                "SELFTEST FAIL: the green arm reported {}",
                py_str_list(&fails)
            ));
            ok = false;
        }
    }

    // A carrier with no over-capacity witness: FAIL, naming that carrier.
    if let Some(fails) = graded(
        fixture(32, 32, &[0x03]),
        "uncovered arm",
        &mut report,
        &mut ok,
    ) {
        if !fails.iter().any(|f| f.contains("ATTACHMENT_EXT_ID_DEL")) {
            report.out(format!(
                "SELFTEST FAIL: the uncovered carrier was not named: {}",
                py_str_list(&fails)
            ));
            ok = false;
        }
    }

    // The codegen capacity moved and the Rust mirror did not.
    if let Some(fails) = graded(
        fixture(64, 32, &[0x03, 0x02]),
        "mirror arm",
        &mut report,
        &mut ok,
    ) {
        if !fails.iter().any(|f| f.contains(QUERY_CAP_CONST)) {
            report.out(format!(
                "SELFTEST FAIL: the unbound mirror was not caught: {}",
                py_str_list(&fails)
            ));
            ok = false;
        }
    }

    // An empty carrier population is a hard failure, never a pass.
    let mut files = fixture(32, 32, &[0x03, 0x02]);
    files.insert(
        ATTACHMENT_SSOT.to_string(),
        "// no carrier declared\n".to_string(),
    );
    if grade(&corpus_of(files), &mut report).is_ok() {
        report.out("SELFTEST FAIL: an empty carrier set reported a verdict");
        ok = false;
    }

    // The carriers name `body_ext_id` entries: resolved, the green arm stays green.
    let path_form = |witness_ids: &[u128]| {
        let mut files = fixture(32, 32, witness_ids);
        files.insert(ATTACHMENT_SSOT.to_string(), PATH_FORM_SSOT.to_string());
        files.insert(EXT_HEADER.to_string(), PATH_FORM_EXT_HEADER.to_string());
        files
    };
    if let Some(fails) = graded(
        path_form(&[0x03, 0x02]),
        "path-form green arm",
        &mut report,
        &mut ok,
    ) {
        if !fails.is_empty() {
            report.out(format!(
                "SELFTEST FAIL: the path-form green arm reported {}",
                py_str_list(&fails)
            ));
            ok = false;
        }
    }
    // ... and still discriminates: drop the Del witness, Del is named.
    if let Some(fails) = graded(
        path_form(&[0x03]),
        "path-form uncovered arm",
        &mut report,
        &mut ok,
    ) {
        if !fails.iter().any(|f| f.contains("ATTACHMENT_EXT_ID_DEL")) {
            report.out(format!(
                "SELFTEST FAIL: a path-form carrier went unwitnessed silently: {}",
                py_str_list(&fails)
            ));
            ok = false;
        }
    }

    // A path naming an entry `body_ext_id` does not declare, and a right-hand side that is
    // neither form: both refuse, never skip.
    for rhs in ["crate::ext_header::body_ext_id::NOWHERE", "some_fn()"] {
        let mut files = fixture(32, 32, &[0x03]);
        files.insert(
            ATTACHMENT_SSOT.to_string(),
            format!("pub const ATTACHMENT_EXT_ID_PUSH: u8 = {rhs};\n"),
        );
        files.insert(EXT_HEADER.to_string(), PATH_FORM_EXT_HEADER.to_string());
        if grade(&corpus_of(files), &mut report).is_ok() {
            report.out(format!(
                "SELFTEST FAIL: `{rhs}` was read as a carrier value"
            ));
            ok = false;
        }
    }

    report.out(format!(
        "attachment capacity witness gate selftest: {}",
        if ok { "OK" } else { "FAILED" }
    ));
    report.code = u8::from(!ok);
    report
}

fn check_corpus(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    match grade(corpus, &mut report) {
        Err(GateError(message)) => {
            report.err(format!("attachment capacity witness gate: {message}"));
            report.code = 1;
        }
        Ok(failures) if !failures.is_empty() => {
            report.err("");
            for f in failures {
                report.err(format!("attachment capacity witness gate: {f}"));
            }
            report.code = 1;
        }
        Ok(_) => report.out("attachment capacity witness gate OK"),
    }
    report
}

/// The gate.
pub struct AttachmentCapacityWitnessGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AttachmentCapacityWitnessGate;

impl Gate for AttachmentCapacityWitnessGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify attachment_capacity_witness_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check_corpus(corpus),
            Err(e) => Report::refused(format!("attachment capacity witness gate: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        run_selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str) {
            Some("--selftest") => self.selftest(cx),
            Some(other) => {
                let mut report = Report::default();
                report.err(format!("unknown argument: {other}"));
                report.code = 2;
                report
            }
            None => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "attachment_capacity_witness_gate");
    }

    fn graded_text(files: BTreeMap<String, String>) -> (Result<Vec<String>, GateError>, String) {
        let mut report = Report::default();
        let result = grade(&corpus_of(files), &mut report);
        (result, report.stdout)
    }

    #[test]
    fn attachment_capacity_witness_gate_selftest_passes() {
        let report = run_selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("attachment capacity witness gate selftest: OK\n"));
        assert!(
            !report.stdout.contains("SELFTEST FAIL"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn attachment_capacity_witness_gate_green_arm_prints_each_carrier_by_id() {
        let (result, stdout) = graded_text(fixture(32, 32, &[0x03, 0x02]));
        assert_eq!(result, Ok(Vec::new()));
        assert_eq!(
            stdout,
            "attachment capacity witness: cap=32 from deploy/codec_node.yaml; 2 carrier(s) \
             declared\n  OK  ATTACHMENT_EXT_ID_DEL (0x02) -> 1 witness(es)\n        \
             crates/wz-session-core/src/request_build.rs::witness_02\n  OK  \
             ATTACHMENT_EXT_ID_PUSH (0x03) -> 1 witness(es)\n        \
             crates/wz-session-core/src/request_build.rs::witness_03\n"
        );
    }

    #[test]
    fn attachment_capacity_witness_gate_names_the_unwitnessed_carrier() {
        let (result, stdout) = graded_text(fixture(32, 32, &[0x03]));
        let fails = result.expect("a verdict");
        assert_eq!(fails.len(), 1);
        assert!(fails[0].starts_with("ATTACHMENT_EXT_ID_DEL (ext id 0x02) has NO"));
        assert!(fails[0].contains("asserts its 0x42 header"));
        assert!(stdout.contains("  GAP ATTACHMENT_EXT_ID_DEL (0x02) -> 0 witness(es)\n"));
    }

    #[test]
    fn attachment_capacity_witness_gate_catches_an_unbound_mirror() {
        let (result, _) = graded_text(fixture(64, 32, &[0x03, 0x02]));
        let fails = result.expect("a verdict");
        assert!(fails[0].starts_with(
            "crates/wz-session-core/src/request_build.rs: QUERY_EXT_ZBUF_MAX_LEN = 32 but"
        ));
    }

    #[test]
    fn attachment_capacity_witness_gate_reads_the_capacity_off_its_own_codec() {
        let files = fixture(32, 32, &[]);
        assert_eq!(node_capacity(&files[NODE_DEPLOYMENT]), Ok(32));
        assert!(
            node_capacity("codecs:\n  query:\n    capacity:\n      value: 1\n")
                .unwrap_err()
                .0
                .contains("no `ext_zbuf:` codec entry")
        );
        assert!(node_capacity("codecs:\n  ext_zbuf:\n    other: 1\n")
            .unwrap_err()
            .0
            .contains("states no `capacity:`"));
        assert!(
            node_capacity("codecs:\n  ext_zbuf:\n    capacity:\n      slices: 1\n")
                .unwrap_err()
                .0
                .contains("holds no `value` capacity")
        );
    }

    #[test]
    fn attachment_capacity_witness_gate_refuses_a_carrier_it_cannot_read() {
        assert!(carrier_ids("// none\n", "")
            .unwrap_err()
            .0
            .contains("is empty"));
        assert!(
            carrier_ids("pub const ATTACHMENT_EXT_ID_PUSH: u8 = some_fn();\n", "")
                .unwrap_err()
                .0
                .contains("is neither a literal nor")
        );
        assert!(carrier_ids(
            "pub const ATTACHMENT_EXT_ID_PUSH: u8 = crate::ext_header::body_ext_id::NOWHERE;\n",
            PATH_FORM_EXT_HEADER
        )
        .unwrap_err()
        .0
        .contains("does not declare as a literal"));
        assert_eq!(
            carrier_ids(PATH_FORM_SSOT, PATH_FORM_EXT_HEADER),
            Ok(vec![
                ("ATTACHMENT_EXT_ID_PUSH".to_string(), 3),
                ("ATTACHMENT_EXT_ID_DEL".to_string(), 2)
            ])
        );
    }

    #[test]
    fn attachment_capacity_witness_gate_reads_numbers_as_python_int_does() {
        assert_eq!(py_int("0x1F", true), Ok(31));
        assert_eq!(py_int("00", true), Ok(0));
        assert!(py_int("03", true).is_err());
        assert_eq!(py_int("03", false), Ok(3));
    }

    #[test]
    fn attachment_capacity_witness_gate_blanks_comments_and_strings_in_place() {
        let src: Vec<char> = "a // {\n\"}\" r#\"{\"# /* { /* } */ */ b".chars().collect();
        let blanked: String = strip_uninteresting(&src).into_iter().collect();
        assert_eq!(blanked.chars().count(), src.len());
        assert!(!blanked.contains('{') && !blanked.contains('}'));
        assert!(blanked.starts_with("a ") && blanked.ends_with(" b"));
        assert_eq!(blanked.matches('\n').count(), 1);
    }

    #[test]
    fn attachment_capacity_witness_gate_takes_an_unclosed_body_to_the_end() {
        let bodies = test_bodies("#[test]\nfn t() {\n    let x = \"\u{e9}{\";\n    {\n");
        assert_eq!(
            bodies,
            vec![(
                "t".to_string(),
                "{\n    let x = \"\u{e9}{\";\n    {\n".to_string()
            )]
        );
    }

    #[test]
    fn attachment_capacity_witness_gate_refuses_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("."));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(report.stderr, "unknown argument: --check\n");
    }
}
