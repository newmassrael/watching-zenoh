// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `sn-res-words`: the four SN-resolution words are upstream's, and every site that spells one
//! is held to the same mapping.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! sn_resolution_words`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The four SN-resolution words are upstream's (`Bits::S8..S64`, paired with their codes by
//! `Bits::to_str`), and every site that spells one is held to the same mapping. `--check` binds
//! [`WORDS`] to the router pin of `scripts/build-zenohd.sh` and holds both in-tree populations to
//! it: the words of `dissect.rs::sn_res_word` and the interop lane's `(word, code)` constant pairs.
//! `--derive` re-derives the mapping from upstream's own source wherever this machine keeps it, and
//! skips when it does not unless `--require` is given.
//!
//! # Differences from the script
//!
//! 1. A file of the tree that `--check` or the selftest needs and the corpus does not hold is
//!    refused with one line, where the script dies on the exception; a file that is not UTF-8
//!    is decoded with replacement, where the script raises.
//! 2. Upstream's source is read from the disk, as the script reads it, being outside the tree;
//!    it is decoded with replacement.
//! 3. An arm code written in decimal with a leading zero (the script dies on it), past `u128`,
//!    or in digits that are not ASCII is no arm the reading can place, so the function yields
//!    no mapping; a code constant of the interop lane past `u128` or in such digits is not
//!    read as a pair.
//! 4. The selftest's readings of upstream take the text, where the script writes each fixture
//!    to a scratch file first; its two checkout cases still build a checkout in a scratch
//!    directory, and a directory that cannot be made fails those cases.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{decode_replace, strip, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::scratch::TempDir;
use wz_corpus::trace::Outside;
use wz_corpus::{Corpus, Tracer};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::{checkout_at_pin, pathlib_str, pinned, UPSTREAM};
use crate::pylib::test_sources;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// The router pin this mapping was derived at.
pub const PIN: &str = "1.10.2";
const BUILD_ZENOHD: &str = "scripts/build-zenohd.sh";

/// code -> word, from `Bits`'s discriminants and `Bits::to_str`.
pub const WORDS: [(u128, &str); 4] = [
    (0b00, "8bit"),
    (0b01, "16bit"),
    (0b10, "32bit"),
    (0b11, "64bit"),
];

const DISSECT: &str = "crates/wz-session-core/src/dissect.rs";
const INTEROP: &str = "crates/wz-integration-tests/tests/wz_negotiated_axes_zenohd_interop.rs";

/// The upstream file this mapping comes from, relative to a checkout; assembled from segments,
/// as the script assembles it, because it is a path the program opens and not a citation.
fn upstream_rel() -> String {
    ["commons", "zenoh-protocol", "src", "core", "resolution.rs"].join("/")
}

/// A mapping from code to word.
pub type Mapping = BTreeMap<u128, String>;

fn words() -> Mapping {
    WORDS.iter().map(|(c, w)| (*c, (*w).to_string())).collect()
}

static FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"fn sn_res_word\(.*?\)\s*->\s*&'static str\s*\{(.*?)\n\}",
        pyre::S,
    )
});
static ARM_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"(0b[01]{1,8}|_)\s*=>\s*"([^"]+)""#, pyre::NONE));
static INDEX_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"SN_RES_WORDS\[usize::from\(code\s*&\s*0b11\)\]",
        pyre::NONE,
    )
});
static ARRAY_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"const SN_RES_WORDS:\s*\[&str;\s*4\]\s*=\s*\[([^\]]*)\];",
        pyre::NONE,
    )
});
static QUOTED_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]*)""#, pyre::NONE));
static UNPACK_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"let\s*\[([^\]]*)\]\s*=\s*SN_RES_WORDS\s*;", pyre::NONE));
static MASK_MATCH_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"match\s+code\s*&\s*0b11\s*\{", pyre::NONE));
static NAME_ARM_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(0b[01]{1,8}|\d+|_)\s*=>\s*([a-z_][a-z0-9_]*)\s*,",
        pyre::NONE,
    )
});
static CONST_STR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^const ([A-Z0-9_]+):\s*&str\s*=\s*"([^"]+)";"#, pyre::M));
static CONST_U8_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^const ([A-Z0-9_]+):\s*u8\s*=\s*(\d+);", pyre::M));
static PIN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^ZENOHD_VERSION="\$\{ZENOHD_VERSION:-([^}"]+)\}""#,
        pyre::M,
    )
});
static UP_VARIANT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(U\d+)\s*=\s*(0b[01]{2})", pyre::NONE));
static UP_CONST_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"const (S\d+):\s*&'static str\s*=\s*"([^"]+)""#,
        pyre::NONE,
    )
});
static UP_TO_STR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Bits::(U\d+)\s*=>\s*Self::(S\d+)", pyre::NONE));

/// The default of `ZENOHD_VERSION` in `build-zenohd.sh`.
pub fn pinned_router_version(text: &str) -> Option<String> {
    PIN_RE.search(text).map(|m| m.g(1).to_string())
}

/// Python's `int(code, 0)` for the codes an arm can be written in; none where the script dies
/// or the value is past `u128`.
fn int0(code: &str) -> Option<u128> {
    if let Some(bits) = code.strip_prefix("0b") {
        return u128::from_str_radix(bits, 2).ok();
    }
    if !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if code.len() > 1 && code.starts_with('0') && code.bytes().any(|b| b != b'0') {
        return None;
    }
    code.parse().ok()
}

fn quoted(items: &str) -> Vec<String> {
    QUOTED_RE
        .finditer(items)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

/// `sn_res_word`'s own answer, code -> word, in whichever of its three forms it is written.
pub fn wz_mapping(text: &str) -> Mapping {
    let Some(func) = FN_RE.search(text) else {
        return Mapping::new();
    };
    let body = func.g(1);
    if INDEX_RE.search(body).is_some() {
        let Some(array) = ARRAY_RE.search(text) else {
            return Mapping::new();
        };
        let words = quoted(array.g(1));
        if words.len() != 4 {
            return Mapping::new();
        }
        return (0u128..).zip(words).collect();
    }
    if let Some(unpack) = UNPACK_RE.search(body) {
        let Some(array) = ARRAY_RE.search(text) else {
            return Mapping::new();
        };
        if MASK_MATCH_RE.search(body).is_none() {
            return Mapping::new();
        }
        let words = quoted(array.g(1));
        let names: Vec<&str> = unpack
            .g(1)
            .split(',')
            .map(strip)
            .filter(|n| !n.is_empty())
            .collect();
        let distinct: BTreeSet<&str> = names.iter().copied().collect();
        if words.len() != 4 || names.len() != 4 || distinct.len() != 4 {
            return Mapping::new();
        }
        let word_of: BTreeMap<&str, &String> = names.iter().copied().zip(&words).collect();
        let mut arms: Vec<(String, String)> = Vec::new();
        for arm in NAME_ARM_RE.finditer(body) {
            let Some(word) = word_of.get(arm.g(2)) else {
                return Mapping::new();
            };
            arms.push((arm.g(1).to_string(), (*word).clone()));
        }
        return with_catch_all(&arms);
    }
    let arms: Vec<(String, String)> = ARM_RE
        .finditer(body)
        .iter()
        .map(|arm| (arm.g(1).to_string(), arm.g(2).to_string()))
        .collect();
    with_catch_all(&arms)
}

/// Code -> word from `(code, word)` arms, the `_` arm taking the one code the others leave;
/// nothing when they leave more or fewer than one.
fn with_catch_all(arms: &[(String, String)]) -> Mapping {
    let mut out = Mapping::new();
    let mut catch_all: Option<&String> = None;
    for (code, word) in arms {
        if code == "_" {
            catch_all = Some(word);
        } else {
            let Some(code) = int0(code) else {
                return Mapping::new();
            };
            out.insert(code, word.clone());
        }
    }
    if let Some(word) = catch_all {
        let rest: Vec<u128> = (0..4).filter(|c| !out.contains_key(c)).collect();
        let [code] = rest.as_slice() else {
            return Mapping::new();
        };
        out.insert(*code, word.clone());
    }
    out
}

/// One interop pair: the spelling constant's name, its word and its code.
pub type Pair = (String, String, u128);

/// Python's `dict[name] = value` over matches: the first place, the last value.
fn by_name(re: &Re, text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for m in re.finditer(text) {
        match out.iter_mut().find(|(name, _)| name == m.g(1)) {
            Some(slot) => slot.1 = m.g(2).to_string(),
            None => out.push((m.g(1).to_string(), m.g(2).to_string())),
        }
    }
    out
}

/// `(name, word, code)` for each `*_RESOLUTION` / `*_RES_CODE` constant pair.
pub fn interop_pairs(text: &str) -> Vec<Pair> {
    let codes = by_name(&CONST_U8_RE, text);
    let mut out = Vec::new();
    for (name, word) in by_name(&CONST_STR_RE, text) {
        let Some(stem) = name.strip_suffix("_RESOLUTION") else {
            continue;
        };
        let code_name = format!("{stem}_RES_CODE");
        let Some((_, code)) = codes.iter().find(|(n, _)| *n == code_name) else {
            continue;
        };
        if let Ok(code) = code.parse::<u128>() {
            out.push((name, word, code));
        }
    }
    out
}

/// `Bits`'s discriminants joined to its `S*` constants through `to_str`, read from upstream's
/// source text.
pub fn upstream_mapping(text: &str) -> Mapping {
    let variants = by_name(&UP_VARIANT_RE, text);
    let consts = by_name(&UP_CONST_RE, text);
    let to_str = by_name(&UP_TO_STR_RE, text);
    let mut out = Mapping::new();
    for (variant, bits) in variants {
        let Some(code) = bits
            .strip_prefix("0b")
            .and_then(|b| u128::from_str_radix(b, 2).ok())
        else {
            continue;
        };
        let Some((_, konst)) = to_str.iter().find(|(v, _)| *v == variant) else {
            continue;
        };
        if let Some((_, word)) = consts.iter().find(|(c, _)| c == konst) {
            out.insert(code, word.clone());
        }
    }
    out
}

/// `Path(os.environ.get("HOME", "~"))`.
fn home(tracer: &Tracer) -> String {
    let home = tracer
        .var_os("HOME")
        .map(|h| h.to_string_lossy().into_owned());
    pathlib_str(&home.unwrap_or_else(|| "~".to_string()))
}

/// `str(Path(root) / rel)`.
fn joined(root: &str, rel: &str) -> String {
    PathBuf::from(pathlib_str(root))
        .join(rel)
        .display()
        .to_string()
}

/// Upstream's resolution source AT [`PIN`], wherever this machine keeps it: a hand-kept
/// checkout (`env_src`, then `<home>/zenoh-ref`) only when it declares the pin, then the
/// pinned checkout `pinned_root` gives, then the registry crate keyed by the pin.
pub fn upstream_source(
    up: Outside<'_>,
    env_src: Option<&str>,
    home: &str,
    pinned_root: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    let rel = upstream_rel();
    let mut roots: Vec<String> = Vec::new();
    if let Some(env) = env_src.filter(|e| !e.is_empty()) {
        roots.push(pathlib_str(env));
    }
    roots.push(joined(home, "zenoh-ref"));
    for root in &roots {
        let cand = joined(root, &rel);
        if up.is_file(&cand) && checkout_at_pin(up, root, PIN) {
            return Ok(Some(cand));
        }
    }
    if let Some(root) = pinned_root()? {
        let cand = joined(&root, &rel);
        if up.is_file(&cand) {
            return Ok(Some(cand));
        }
    }
    let registry = PathBuf::from(joined(home, ".cargo/registry/src"));
    let mut dirs: Vec<PathBuf> = up
        .read_dir(&registry)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    for dir in dirs {
        let cand = dir.join(format!("zenoh-protocol-{PIN}/src/core/resolution.rs"));
        if up.is_file(&cand) {
            return Ok(Some(cand.display().to_string()));
        }
    }
    Ok(None)
}

/// Python's `str()` of a word that may be absent.
fn shown(word: Option<&String>) -> &str {
    word.map_or("None", String::as_str)
}

/// The verdict of `--check` over the three files' text: `(rc, report, failures)`.
pub fn check_all(
    dissect_text: &str,
    interop_text: &str,
    pin_text: &str,
) -> (u8, Vec<String>, Vec<String>) {
    let mut rc = 0;
    let mut report = Vec::new();
    let mut fail = Vec::new();
    let words = words();

    match pinned_router_version(pin_text) {
        None => {
            fail.push(format!(
                "  sn-res-words FAIL: could not read ZENOHD_VERSION's default out of\n    \
                 {BUILD_ZENOHD}. The mapping is bound to the router pin, and a\n    binding whose \
                 other end cannot be read is not a binding."
            ));
            rc = 1;
        }
        Some(stated) if stated != PIN => {
            fail.push(format!(
                "  sn-res-words FAIL: this file pins `{PIN}` and {BUILD_ZENOHD} says\n    \
                 `{stated}`. Re-derive the words from that release (`--derive`)\n    and move PIN \
                 in the same commit -- a mapping carried across a pin\n    bump is one nobody \
                 re-read."
            ));
            rc = 1;
        }
        Some(_) => {}
    }

    let wz = wz_mapping(dissect_text);
    if wz.is_empty() {
        fail.push(format!(
            "  sn-res-words FAIL: no `sn_res_word` answer (a match arm, or the `SN_RES_WORDS` \
             index and its four words) was parsed out of\n    {DISSECT}. That is the reader \
             having stopped reading, not the\n    function having no answers -- a population of \
             zero is not a pass."
        ));
        rc = 1;
    } else {
        let codes: BTreeSet<u128> = words.keys().chain(wz.keys()).copied().collect();
        for code in codes {
            let (mine, theirs) = (words.get(&code), wz.get(&code));
            if mine == theirs {
                continue;
            }
            rc = 1;
            fail.push(format!(
                "  sn-res-words FAIL: code {code:#04b} is `{}` in\n    {DISSECT} and `{}` here. \
                 These are upstream's spellings;\n    fix the one that drifted, and if upstream \
                 moved, `--derive` first.",
                shown(theirs),
                shown(mine)
            ));
        }
    }

    let pairs = interop_pairs(interop_text);
    if pairs.is_empty() {
        fail.push(format!(
            "  sn-res-words FAIL: no `<NAME>_RESOLUTION` / `<NAME>_RES_CODE`\n    constant pair \
             was parsed out of {INTEROP}. That lane is what gives\n    two of these words a WIRE \
             witness; a reader that finds none of\n    them has stopped reading."
        ));
        rc = 1;
    }
    for (name, word, code) in &pairs {
        let mapped = words.get(code);
        if mapped != Some(word) {
            rc = 1;
            fail.push(format!(
                "  sn-res-words FAIL: {name} is `{word}` with code {code}, and\n    this mapping \
                 says code {code} is `{}`. The lane feeds\n    that spelling to a genuine zenohd, \
                 so the pair has to be\n    upstream's.",
                shown(mapped)
            ));
        }
    }

    if rc == 0 {
        let names: Vec<&str> = pairs.iter().map(|(n, _, _)| n.as_str()).collect();
        report.push(format!(
            "  sn-res-words: {} word(s) at router pin {PIN}; {} `sn_res_word` arm(s) agree; {} \
             interop (word, code) pair(s) checked ({})",
            words.len(),
            wz.len(),
            pairs.len(),
            names.join(", ")
        ));
    } else {
        report.push(format!(
            "  sn-res-words: READ {} word(s) at router pin {PIN}, {} `sn_res_word` arm(s) and {} \
             interop pair(s); the FAIL line(s) above say which disagreed. This line is not a \
             pass.",
            words.len(),
            wz.len(),
            pairs.len()
        ));
    }
    (rc, report, fail)
}

/// The interop test file, wherever the crate keeps it.
fn interop_path(corpus: &Corpus) -> String {
    let (dir, file) = INTEROP.rsplit_once('/').unwrap_or(("", INTEROP));
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    test_sources::locate(corpus, dir, stem).unwrap_or_else(|| INTEROP.to_string())
}

/// The three files `--check` reads, as text: `(dissect, interop, pin)`.
type Shipped = (String, String, String);

fn shipped(cx: &Context) -> Result<Shipped, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let read = |path: &str| -> Result<String, String> {
        match corpus.file(path).map(|f| f.bytes()) {
            Some(Ok(bytes)) => Ok(universal_newlines(&decode_replace(bytes))),
            _ => Err(format!("sn-res-words: {path} cannot be read")),
        }
    };
    Ok((
        read(DISSECT)?,
        read(&interop_path(corpus))?,
        read(BUILD_ZENOHD)?,
    ))
}

fn cmd_check(cx: &Context, report: &mut Report) -> u8 {
    let (dis, inter, pin) = match shipped(cx) {
        Ok(texts) => texts,
        Err(e) => {
            report.err(e);
            return 1;
        }
    };
    let (rc, lines, fail) = check_all(&dis, &inter, &pin);
    for line in fail {
        report.err(line);
    }
    for line in lines {
        report.out(line);
    }
    rc
}

/// `cmd_derive` over upstream's source, found or not: `(its path, its text)`.
fn derive(src: Option<(&str, &str)>, require: bool, report: &mut Report) -> u8 {
    let Some((path, text)) = src else {
        if require {
            report.err(format!(
                "  sn-res-words FAIL -- required, and no zenoh-protocol source at\n    {PIN} was \
                 found (set WZ_ZENOH_SRC to a checkout of {PIN}; a\n    checkout of another \
                 release is passed over)."
            ));
            return 1;
        }
        report.out(
            "  sn-res-words SKIP -- no zenoh-protocol source on this machine; the pin binding \
             is what holds the mapping here",
        );
        return 0;
    };
    let theirs = upstream_mapping(text);
    if theirs.is_empty() {
        report.err(format!(
            "  sn-res-words FAIL: {path} parsed to NO (code, word) pair. Upstream\n    may have \
             restructured `Bits`; read it before moving anything."
        ));
        return 1;
    }
    let words = words();
    let mut rc = 0;
    let codes: BTreeSet<u128> = words.keys().chain(theirs.keys()).copied().collect();
    for code in codes {
        if words.get(&code) != theirs.get(&code) {
            rc = 1;
            report.err(format!(
                "  sn-res-words FAIL: upstream says code {code:#04b} is `{}` and this file says \
                 `{}`.\n    Upstream is the fact; move WORDS and re-run `--check`.",
                shown(theirs.get(&code)),
                shown(words.get(&code))
            ));
        }
    }
    if rc == 0 {
        report.out(format!(
            "  sn-res-words: upstream at {path} carries {} (code, word) pair(s), all matching",
            theirs.len()
        ));
    } else {
        report.out(format!("  sn-res-words: read upstream at {path}"));
    }
    rc
}

fn pinned_root(cx: &Context) -> Result<Option<String>, String> {
    Ok(pinned(cx)?.map(|pin| pin.shown().to_string()))
}

fn cmd_derive(cx: &Context, require: bool, report: &mut Report) -> u8 {
    let tracer = cx.tracer();
    let up = tracer.outside(UPSTREAM);
    let env = tracer
        .var_os("WZ_ZENOH_SRC")
        .map(|v| v.to_string_lossy().into_owned());
    let src = match upstream_source(up, env.as_deref(), &home(tracer), || pinned_root(cx)) {
        Ok(src) => src,
        Err(e) => {
            report.err(format!("sn-res-words: {e}"));
            return 1;
        }
    };
    let Some(path) = src else {
        return derive(None, require, report);
    };
    let text = match up.read(&path) {
        Ok(bytes) => universal_newlines(&decode_replace(&bytes)),
        Err(e) => {
            report.err(format!("sn-res-words: {path}: {e}"));
            return 1;
        }
    };
    derive(Some((&path, &text)), require, report)
}

// ---- The selftest ------------------------------------------------------------------------------

const GOOD_FN: &str = concat!(
    "fn sn_res_word(code: u8) -> &'static str {\n",
    "    match code & 0b11 {\n",
    "        0b00 => \"8bit\",\n",
    "        0b01 => \"16bit\",\n",
    "        0b10 => \"32bit\",\n",
    "        _ => \"64bit\",\n",
    "    }\n",
    "}\n",
);

const INDEXED_FN: &str = concat!(
    "fn sn_res_word(code: u8) -> &'static str {\n",
    "    SN_RES_WORDS[usize::from(code & 0b11)]\n",
    "}\n\n",
    "pub(crate) const SN_RES_WORDS: [&str; 4] = [\"8bit\", \"16bit\", \"32bit\", \"64bit\"];\n",
);

const UNPACKED_FN: &str = concat!(
    "fn sn_res_word(code: u8) -> &'static str {\n",
    "    let [bits8, bits16, bits32, bits64] = SN_RES_WORDS;\n",
    "    match code & 0b11 {\n",
    "        0 => bits8,\n",
    "        1 => bits16,\n",
    "        2 => bits32,\n",
    "        _ => bits64,\n",
    "    }\n",
    "}\n\n",
    "pub(crate) const SN_RES_WORDS: [&str; 4] = [\"8bit\", \"16bit\", \"32bit\", \"64bit\"];\n",
);

const GOOD_INTEROP: &str = concat!(
    "const NON_DEFAULT_RESOLUTION: &str = \"16bit\";\n",
    "const NON_DEFAULT_RES_CODE: u8 = 1;\n",
    "const DEFAULT_RESOLUTION: &str = \"32bit\";\n",
    "const DEFAULT_RES_CODE: u8 = 2;\n",
);

const GOOD_UPSTREAM: &str = concat!(
    "pub enum Bits {\n",
    "    U8 = 0b00,\n    U16 = 0b01,\n",
    "    U32 = 0b10,\n    U64 = 0b11,\n}\n",
    "impl Bits {\n",
    "    const S8: &'static str = \"8bit\";\n",
    "    const S16: &'static str = \"16bit\";\n",
    "    const S32: &'static str = \"32bit\";\n",
    "    const S64: &'static str = \"64bit\";\n",
    "    pub const fn to_str(self) -> &'static str {\n",
    "        match self {\n",
    "            Bits::U8 => Self::S8,\n",
    "            Bits::U16 => Self::S16,\n",
    "            Bits::U32 => Self::S32,\n",
    "            Bits::U64 => Self::S64,\n",
    "        }\n    }\n}\n",
);

/// The selftest's tally: each failed case is a line on stderr.
#[derive(Default)]
struct Cases {
    passed: usize,
    failed: usize,
    report: Report,
}

impl Cases {
    fn case(&mut self, name: &str, ok: bool) {
        if ok {
            self.passed += 1;
        } else {
            self.failed += 1;
            self.report
                .err(format!("  sn-res-words SELFTEST `{name}` FAILED"));
        }
    }
}

fn pairs(items: &[(&str, &str, u128)]) -> Vec<Pair> {
    items
        .iter()
        .map(|(n, w, c)| ((*n).to_string(), (*w).to_string(), *c))
        .collect()
}

/// The cases over the script's own fixtures.
fn fixture_cases(cases: &mut Cases) {
    let words = words();
    cases.case(
        "the shipped function maps all four codes",
        wz_mapping(GOOD_FN) == words,
    );
    cases.case(
        "a renamed word is a different mapping",
        wz_mapping(&GOOD_FN.replace("\"32bit\"", "\"32bits\"")) != words,
    );
    cases.case(
        "a dropped arm leaves the catch-all ambiguous, so nothing is claimed",
        wz_mapping(&GOOD_FN.replace("        0b01 => \"16bit\",\n", "")).is_empty(),
    );
    cases.case(
        "a function this reader cannot find yields NO mapping, not a pass",
        wz_mapping("fn something_else() {}").is_empty(),
    );

    cases.case(
        "the indexed form maps all four codes from the const",
        wz_mapping(INDEXED_FN) == words,
    );
    cases.case(
        "a reordered const is a different mapping",
        wz_mapping(&INDEXED_FN.replace("\"16bit\", \"32bit\"", "\"32bit\", \"16bit\"")) != words,
    );
    cases.case(
        "an indexed function whose const is gone yields NO mapping",
        wz_mapping(
            INDEXED_FN
                .split("pub(crate) const")
                .next()
                .unwrap_or_default(),
        )
        .is_empty(),
    );
    cases.case(
        "a const of another length yields NO mapping",
        wz_mapping(
            &INDEXED_FN
                .replace("; 4]", "; 3]")
                .replace(", \"64bit\"", ""),
        )
        .is_empty(),
    );
    cases.case(
        "an index wider than the two-bit mask is not read as the mapping",
        wz_mapping(&INDEXED_FN.replace("0b11)", "0b111)")).is_empty(),
    );

    cases.case(
        "the unpacked form maps all four codes through the names",
        wz_mapping(UNPACKED_FN) == words,
    );
    cases.case(
        "two arms swapped are a different mapping",
        wz_mapping(
            &UNPACKED_FN
                .replace("1 => bits16", "1 => bitsX")
                .replace("2 => bits32", "2 => bits16")
                .replace("1 => bitsX", "1 => bits32"),
        ) != words,
    );
    cases.case(
        "an arm naming no place of the const yields NO mapping",
        wz_mapping(&UNPACKED_FN.replace("2 => bits32", "2 => other")).is_empty(),
    );
    cases.case(
        "an unpacked match wider than the two-bit mask is not read as the mapping",
        wz_mapping(&UNPACKED_FN.replace("code & 0b11", "code & 0b111")).is_empty(),
    );
    cases.case(
        "an unpacked function whose const is gone yields NO mapping",
        wz_mapping(
            UNPACKED_FN
                .split("pub(crate) const")
                .next()
                .unwrap_or_default(),
        )
        .is_empty(),
    );

    cases.case(
        "the interop pairs are read whole",
        interop_pairs(GOOD_INTEROP)
            == pairs(&[
                ("NON_DEFAULT_RESOLUTION", "16bit", 1),
                ("DEFAULT_RESOLUTION", "32bit", 2),
            ]),
    );
    cases.case(
        "a spelling without its code constant is not a pair",
        interop_pairs("const LONE_RESOLUTION: &str = \"8bit\";\n").is_empty(),
    );
    cases.case(
        "a code that contradicts its spelling is still READ as the pair it is",
        interop_pairs(
            &GOOD_INTEROP.replace("DEFAULT_RES_CODE: u8 = 2", "DEFAULT_RES_CODE: u8 = 3"),
        ) == pairs(&[
            ("NON_DEFAULT_RESOLUTION", "16bit", 1),
            ("DEFAULT_RESOLUTION", "32bit", 3),
        ]),
    );

    cases.case(
        "upstream's Bits joins discriminant to constant through to_str",
        upstream_mapping(GOOD_UPSTREAM) == words,
    );
    cases.case(
        "an upstream that renamed a word is a different mapping",
        upstream_mapping(&GOOD_UPSTREAM.replace("\"64bit\"", "\"64bits\"")) != words,
    );
    cases.case(
        "an upstream this reader cannot parse yields NOTHING, not a pass",
        upstream_mapping("pub enum Bits {}\n").is_empty(),
    );

    cases.case(
        "the pin is read from the shell assignment",
        pinned_router_version("ZENOHD_VERSION=\"${ZENOHD_VERSION:-1.10.0}\"\n").as_deref()
            == Some("1.10.0"),
    );
    cases.case(
        "a pin line this reader cannot find is None, not a default",
        pinned_router_version("ZENOHD_VERSION=1.10.0\n").is_none(),
    );
}

static RES_CONST_LINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^const [A-Z0-9_]+_RES(OLUTION|_CODE).*$", pyre::M));

/// The cases over the verdict itself, on the shipped files and mutations of them.
fn shipped_cases(cases: &mut Cases, dis: &str, inter: &str, pin: &str) {
    let verdict = |d: &str, i: &str, p: &str| -> (u8, String) {
        let (code, _, failures) = check_all(d, i, p);
        (code, failures.join("\n"))
    };
    let (rc0, _) = verdict(dis, inter, pin);
    cases.case("the shipped tree passes", rc0 == 0);

    let renamed = dis
        .replace("\"32bit\", \"64bit\"]", "\"32bits\", \"64bit\"]")
        .replace("0b10 => \"32bit\"", "0b10 => \"32bits\"");
    cases.case(
        "the renamed-word mutation changes the shipped text",
        renamed != dis,
    );
    let (rc1, why) = verdict(&renamed, inter, pin);
    cases.case(
        "a renamed word in sn_res_word reds",
        rc1 == 1 && why.contains("is `32bits` in"),
    );

    let (rc2, why) = verdict(
        &dis.replace("fn sn_res_word", "fn sn_res_word_renamed"),
        inter,
        pin,
    );
    cases.case(
        "a function this gate cannot find reds rather than passing",
        rc2 == 1 && why.contains("no `sn_res_word` answer"),
    );

    let (rc3, why) = verdict(
        dis,
        &inter.replace(
            "DEFAULT_RESOLUTION: &str = \"32bit\"",
            "DEFAULT_RESOLUTION: &str = \"8bit\"",
        ),
        pin,
    );
    cases.case(
        "an interop spelling that contradicts its code reds",
        rc3 == 1 && why.contains("DEFAULT_RESOLUTION is `8bit` with code 2"),
    );

    let (rc4, why) = verdict(dis, &RES_CONST_LINE.sub_str(inter, ""), pin);
    cases.case(
        "an interop lane with no pair left reds",
        rc4 == 1 && why.contains("constant pair was parsed out of"),
    );

    let (rc5, why) = verdict(
        dis,
        inter,
        &pin.replace(&format!("ZENOHD_VERSION:-{PIN}"), "ZENOHD_VERSION:-9.9.9"),
    );
    cases.case(
        "a router pin that moved without re-deriving reds",
        rc5 == 1 && why.contains("and move PIN in the same commit"),
    );
}

/// The resolver takes a hand-kept checkout only when it declares the pin: the same tree at the
/// pin is taken, and at another release it is passed over.
fn checkout_cases(
    up: Outside<'_>,
    cases: &mut Cases,
    home: &str,
    pinned_root: &dyn Fn() -> Result<Option<String>, String>,
) {
    let rel = upstream_rel();
    for (version, taken) in [(PIN, true), ("9.9.8", false)] {
        let name = format!(
            "a hand-kept checkout at {} is {}",
            if taken { "PIN" } else { "another release" },
            if taken { "taken" } else { "passed over" }
        );
        let built = TempDir::new("wz-sn-res-words-").and_then(|tmp| {
            let root = tmp.path.join(format!("zenoh-checkout-{version}"));
            let source = root.join(&rel);
            if let Some(parent) = source.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&source, "// fixture\n")?;
            std::fs::write(
                root.join("Cargo.toml"),
                format!("[workspace.package]\nversion = \"{version}\"\n"),
            )?;
            Ok((tmp, root))
        });
        let Ok((_tmp, root)) = built else {
            cases.case(&name, false);
            continue;
        };
        let root = root.display().to_string();
        let got = upstream_source(up, Some(&root), home, pinned_root);
        let hit = matches!(&got, Ok(Some(path)) if *path == joined(&root, &rel));
        cases.case(&name, got.is_ok() && hit == taken);
    }
}

fn selftest(cx: &Context) -> Report {
    let mut cases = Cases::default();
    fixture_cases(&mut cases);
    let (dis, inter, pin) = match shipped(cx) {
        Ok(texts) => texts,
        Err(e) => {
            cases.report.err(e);
            cases.report.code = 1;
            return cases.report;
        }
    };
    shipped_cases(&mut cases, &dis, &inter, &pin);
    let tracer = cx.tracer();
    checkout_cases(tracer.outside(UPSTREAM), &mut cases, &home(tracer), &|| {
        pinned_root(cx)
    });
    finish(cases)
}

fn finish(mut cases: Cases) -> Report {
    if cases.failed == 0 {
        cases.report.out(format!(
            "  sn-res-words: selftest passed ({} cases, both verdicts)",
            cases.passed
        ));
    }
    cases.report.code = u8::from(cases.failed > 0);
    cases.report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--derive"], "derive"),
    Arg::flag(&["--require"], "require"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description("the four SN-resolution words");

/// The gate.
pub struct SnResolutionWords;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SnResolutionWords;

impl Gate for SnResolutionWords {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify sn_resolution_words")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let mut report = Report::default();
        report.code = cmd_check(cx, &mut report);
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let (check, derive, selftest_mode) = (
            args.flag("check"),
            args.flag("derive"),
            args.flag("selftest"),
        );
        if !(check || derive || selftest_mode) {
            return CLI
                .error(prog, "pass one of --check / --derive / --selftest")
                .into();
        }
        let mut report = Report::default();
        let mut rc = 0;
        if selftest_mode {
            let part = selftest(cx);
            report.stdout.push_str(&part.stdout);
            report.stderr.push_str(&part.stderr);
            rc |= part.code;
        }
        if check {
            rc |= cmd_check(cx, &mut report);
        }
        if derive {
            rc |= cmd_derive(cx, args.flag("require"), &mut report);
        }
        report.code = rc;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "sn_resolution_words");
    }

    /// The pin line of `build-zenohd.sh` at [`PIN`].
    fn pin_line() -> String {
        format!("ZENOHD_VERSION=\"${{ZENOHD_VERSION:-{PIN}}}\"\n")
    }

    /// The interop lane's pairs as the lane writes them, doc lines between.
    const INTEROP_TEXT: &str = concat!(
        "const NON_DEFAULT_RESOLUTION: &str = \"16bit\";\n",
        "/// The wire code `NON_DEFAULT_RESOLUTION` decodes to\n",
        "const NON_DEFAULT_RES_CODE: u8 = 1;\n",
        "const DEFAULT_RESOLUTION: &str = \"32bit\";\n",
        "/// The wire code `DEFAULT_RESOLUTION` decodes to.\n",
        "const DEFAULT_RES_CODE: u8 = 2;\n",
    );

    #[test]
    fn sn_resolution_words_fixture_cases_hold() {
        let mut cases = Cases::default();
        fixture_cases(&mut cases);
        assert_eq!(
            (cases.passed, cases.failed),
            (22, 0),
            "{}",
            cases.report.stderr
        );
    }

    #[test]
    fn sn_resolution_words_shipped_cases_hold_in_each_form() {
        for dis in [GOOD_FN, INDEXED_FN, UNPACKED_FN] {
            let mut cases = Cases::default();
            shipped_cases(&mut cases, dis, INTEROP_TEXT, &pin_line());
            assert_eq!(
                (cases.passed, cases.failed),
                (7, 0),
                "{dis}: {}",
                cases.report.stderr
            );
        }
    }

    #[test]
    fn sn_resolution_words_takes_a_checkout_only_at_the_pin() {
        let home = TempDir::new("wz-sn-res-words-home-").unwrap();
        let mut cases = Cases::default();
        let tracer = Tracer::default();
        checkout_cases(
            tracer.outside(UPSTREAM),
            &mut cases,
            &home.path.display().to_string(),
            &|| Ok(None),
        );
        let report = finish(cases);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  sn-res-words: selftest passed (2 cases, both verdicts)\n"
        );
    }

    #[test]
    fn sn_resolution_words_check_reports_its_reading() {
        let (rc, report, fail) = check_all(UNPACKED_FN, INTEROP_TEXT, &pin_line());
        assert_eq!(rc, 0, "{fail:?}");
        assert_eq!(
            report,
            [
                "  sn-res-words: 4 word(s) at router pin 1.10.2; 4 `sn_res_word` arm(s) agree; 2 \
              interop (word, code) pair(s) checked (NON_DEFAULT_RESOLUTION, DEFAULT_RESOLUTION)"
            ]
        );
        let (rc, report, fail) = check_all(
            &GOOD_FN.replace("0b10 => \"32bit\"", "0b10 => \"32bits\""),
            "",
            "",
        );
        assert_eq!(rc, 1);
        assert_eq!(
            fail,
            [
                "  sn-res-words FAIL: could not read ZENOHD_VERSION's default out of\n    \
                 scripts/build-zenohd.sh. The mapping is bound to the router pin, and a\n    \
                 binding whose other end cannot be read is not a binding.",
                "  sn-res-words FAIL: code 0b10 is `32bits` in\n    \
                 crates/wz-session-core/src/dissect.rs and `32bit` here. These are upstream's \
                 spellings;\n    fix the one that drifted, and if upstream moved, `--derive` \
                 first.",
                "  sn-res-words FAIL: no `<NAME>_RESOLUTION` / `<NAME>_RES_CODE`\n    constant \
                 pair was parsed out of \
                 crates/wz-integration-tests/tests/wz_negotiated_axes_zenohd_interop.rs. That \
                 lane is what gives\n    two of these words a WIRE witness; a reader that \
                 finds none of\n    them has stopped reading.",
            ]
        );
        assert_eq!(
            report,
            ["  sn-res-words: READ 4 word(s) at router pin 1.10.2, 4 `sn_res_word` arm(s) and 0 \
              interop pair(s); the FAIL line(s) above say which disagreed. This line is not a \
              pass."]
        );
        let (rc, _, fail) = check_all(
            UNPACKED_FN,
            &INTEROP_TEXT.replace("DEFAULT_RES_CODE: u8 = 2", "DEFAULT_RES_CODE: u8 = 7"),
            &pin_line(),
        );
        assert_eq!(rc, 1);
        assert_eq!(
            fail,
            [
                "  sn-res-words FAIL: DEFAULT_RESOLUTION is `32bit` with code 7, and\n    this \
              mapping says code 7 is `None`. The lane feeds\n    that spelling to a genuine \
              zenohd, so the pair has to be\n    upstream's."
            ]
        );
    }

    #[test]
    fn sn_resolution_words_reads_an_arm_code_as_int_base_zero_does() {
        assert_eq!(int0("0b10"), Some(2));
        assert_eq!(int0("3"), Some(3));
        assert_eq!(int0("00"), Some(0));
        assert_eq!(int0("01"), None);
        assert!(wz_mapping(&UNPACKED_FN.replace("1 => bits16", "01 => bits16")).is_empty());
        assert_eq!(
            wz_mapping(&UNPACKED_FN.replace("1 => bits16", "0b01 => bits16")),
            words()
        );
    }

    #[test]
    fn sn_resolution_words_derive_skips_fails_or_agrees() {
        let mut report = Report::default();
        assert_eq!(derive(None, false, &mut report), 0);
        assert_eq!(
            report.stdout,
            "  sn-res-words SKIP -- no zenoh-protocol source on this machine; the pin binding is \
             what holds the mapping here\n"
        );
        let mut report = Report::default();
        assert_eq!(derive(None, true, &mut report), 1);
        assert!(report
            .stderr
            .starts_with("  sn-res-words FAIL -- required, and no zenoh-protocol source at\n"));
        let mut report = Report::default();
        assert_eq!(
            derive(Some(("/up/r.rs", GOOD_UPSTREAM)), true, &mut report),
            0
        );
        assert_eq!(
            report.stdout,
            "  sn-res-words: upstream at /up/r.rs carries 4 (code, word) pair(s), all matching\n"
        );
        let mut report = Report::default();
        let renamed = GOOD_UPSTREAM.replace("\"64bit\"", "\"64bits\"");
        assert_eq!(derive(Some(("/up/r.rs", &renamed)), false, &mut report), 1);
        assert_eq!(
            report.stderr,
            "  sn-res-words FAIL: upstream says code 0b11 is `64bits` and this file says \
             `64bit`.\n    Upstream is the fact; move WORDS and re-run `--check`.\n"
        );
        assert_eq!(report.stdout, "  sn-res-words: read upstream at /up/r.rs\n");
        let mut report = Report::default();
        assert_eq!(derive(Some(("/up/r.rs", "")), false, &mut report), 1);
        assert!(report.stderr.contains("parsed to NO (code, word) pair"));
    }

    #[test]
    fn sn_resolution_words_requires_a_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        let usage = CLI.usage("wz-verify sn_resolution_words");
        assert!(usage.starts_with("usage: wz-verify sn_resolution_words [-h] [--check] [--derive]"));
        assert!(usage.ends_with("[--selftest]"));
        assert_eq!(
            report.stderr,
            format!(
                "{usage}\nwz-verify sn_resolution_words: error: pass one of --check / --derive / \
                 --selftest\n"
            )
        );
    }
}
