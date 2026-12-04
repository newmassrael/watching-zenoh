// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `upstream-citation-anchor`: a claim about upstream must still mean something after upstream
//! moves.
//!
//! The gate every hook and lane runs, as `scripts/wz-verify.sh upstream_citation_anchor_gate`:
//! gate 2f of the pre-push hook, the C0 form leg and the Layer Z resolution leg of
//! `scripts/run-ci.sh`, and the prose check of `scripts/append-round.sh`. It is the port of the
//! script of the same name, whose output it gave byte for byte on a tree where the two readers
//! agreed. That script now keeps only the resolver of the pinned checkout and the citation forms
//! its importers use; the rule, the ratchets and every budget are this file's. The functions other
//! gates imported from the script are `pub` here under the same names, so their ports call
//! `crate::gates::upstream_citation_anchor_gate::scan` and the rest the way the Python did.
//!
//! # The rule
//!
//! Upstream moves without this tree, so a line number in a claim about it goes stale silently and
//! then claims something else. A claim is written as an anchor, a backticked upstream path, `@`
//! and a backticked needle, which holds when the path exists at the pin and the needle occurs in
//! that file; a needle that no longer occurs is red. The form is declared, not inferred: a guess at
//! which backtick is load-bearing would grade text nobody wrote as a citation.
//!
//! Every occurrence of an upstream path lands in exactly one bucket, and the scan refuses what it
//! cannot place rather than skipping it: anchored (resolved on both halves, or red), line-form
//! (a path and a line number), bare (neither), and their root-less counterparts, a path written
//! without its root under a declared first segment. `@ REMOVED` after a path declares it gone
//! upstream and is red when the path exists; `@ ABSENT` before a needle declares the needle gone
//! from a surviving file and is red when it comes back. The line-form, bare and root-less buckets
//! are each held by a two-way ratchet: above its budget the commit added one (fix the citation,
//! never the budget), below it the commit removed one (lower the budget in the same commit).
//!
//! The root-less population is derived, not listed. Every directory component of a path the tree
//! already cites with its root is a candidate first segment, less this tree's own directory names,
//! and the candidates not declared are a residue held per segment by a ratchet of its own, so the
//! declared segments cannot quietly be the whole answer. A root-less citation resolves when exactly
//! one of the pin's directories for its segment holds the file; two is refused with "write it with
//! its root", none is a gone path.
//!
//! A gate that cannot measure must not report green: no checkout declaring the pinned version, a
//! population of zero citations and an empty anchored bucket each fail, none is a skip. zenoh-pico,
//! cited by its submodule path, has the same forms and ratchets on an axis of its own, resolved
//! against the submodule at the commit the tree records. A file name with a line number and no
//! directory that names no file this checkout tracks can only be a claim about another tree, and
//! those are held by the basename ratchet.
//!
//! # Where the script spends its time, and how the port does not
//!
//! Read from the script, not measured: every pass over the tree reads every tracked file again
//! (about 4,700 files, 53 MB with the packet captures), decodes it and, for TOML, unescapes it, and
//! there are six such passes (`scan`, the candidate teachers, the residue tally, the missing-root
//! scan, the pico axis and the basename axis). Each pass runs its patterns over the whole text,
//! binary captures included, and `scan` turns every file into a list of characters to mask it.
//! On the resolving side every anchored citation reads its upstream file again (no cache), and
//! every `@ REMOVED` marker and every declared segment walks the whole pinned checkout with
//! `glob("**/...")`, which on a checkout that also holds a build directory is a walk of that
//! directory per marker.
//!
//! The port reads each tracked file once, through the process's one corpus, in parallel, and keeps
//! only the texts that hold a literal some form needs; the passes then run over those texts. The
//! pinned checkout is walked once for the directories `**` visits, and each pinned file is read at
//! most once. The form arm (`--check`) reads nothing of the checkout at all.
//!
//! # Why the output is the same
//!
//! 1. A file is scanned only when its text (decoded, and for TOML unescaped) holds `.rs`, the pico
//!    root followed by `/`, `.c:` or `.h:`: every form needs one of them literally, so a text with
//!    none yields no match of any form.
//! 2. A form that cannot match across whitespace (the line, bare, root-less and residue forms, the
//!    missing-root form, the pico line and bare forms and the basename form) is searched in each
//!    whitespace-delimited token that holds its literal. Its look-behind refuses only `\w`, `/`,
//!    `.` and `-`, and its look-ahead only `:` and a digit, a word character, `-` or `.`; a
//!    whitespace character satisfies both exactly as a text boundary does, so the matches are the
//!    same. It also keeps every search short: `fancy_regex` gives up a search after a million
//!    steps, and its unanchored search spends a step per position.
//! 3. The removal marker's closing `\b` and the pico anchor's `(?![\w-]|\.\w)` are checked outside
//!    the pattern: the rest of either pattern fixes where a match from a given start ends, so the
//!    assertion only accepts or refuses that one match (the pico anchor's is always true there,
//!    since a backtick follows), and a refused start is searched again one character on, as
//!    `re.finditer` does. Both patterns then search the whole text without the step limit.
//! 4. The form arm discards every finding, and no count depends on the checkout without the
//!    root-less locations, which the form arm does not compute; so it resolves nothing instead of
//!    resolving against `.git` and discarding the result.
//!
//! # Differences
//!
//! 1. git runs through `wz_corpus::git`, with the variables that locate a repository removed, for
//!    the tracked listing and for the pico submodule's head; the script inherits them, so under a
//!    caller that exports `GIT_DIR` its `rev-parse` in the submodule reads the superproject.
//! 2. A failure of that git listing is a refusal naming git's message, exit 1; the script stops
//!    with a `CalledProcessError` traceback.
//! 3. A relative `WZ_ARTIFACT_ROOT` is refused with `ValueError: <its message>`, exit 1; the script
//!    stops with that `ValueError` in a traceback.
//! 4. `~user` in `HOME`-derived paths is not expanded, and an unset `HOME` leaves `~` as written;
//!    the script asks the password database.
//! 5. A pinned file that cannot be read is read as empty; the script stops with a traceback.
//! 6. A TOML `\u`/`\U` escape naming a surrogate decodes to U+FFFD; Python keeps a lone surrogate,
//!    which it then cannot print.
//! 7. `--help` prints the 80-column layout argparse gives a pipe; `COLUMNS` is not read.
//! 8. The selftest's own-source checks read this file, not the script, and run on the real tree's
//!    candidates; its fixtures are trees handed in whole and pinned checkouts in a directory of its
//!    own, not git repositories.
//! 9. [`resolved_spans`] gives byte offsets, which a Rust caller indexes a `str` by; the script
//!    gives code-point offsets.
//! 10. `UPSTREAM_VERSION` is read from the tree's `scripts/lib/upstream_feature_census.py` (its
//!     `UPSTREAM_VERSION = "..."` line); the script imports that module, and a module that does not
//!     import is a missing checkout there too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use wz_corpus::pyre::{self, Re};
use wz_corpus::{git, py, SourceFile};

use crate::gate::{Context, Gate, Report};

const PROG: &str = "upstream_citation_anchor_gate.py";

/// Tracked subtrees and the one file that are not this tree's prose (the script's docstring of
/// `SKIP_PREFIXES` says why each).
pub const SKIP_PREFIXES: [&str; 5] = [
    "vendor/",
    "out/",
    "docs/.atomic/",
    "third-party/",
    "crates/wz-zenoh/DEFAULT_CONFIG.json5",
];

/// The pin's top-level directories this gate knows, declared and judged against the pin by
/// [`upstream_roots_missing`].
pub const UPSTREAM_ROOTS: [&str; 7] = [
    "io",
    "commons",
    "zenoh",
    "plugins",
    "zenoh-ext",
    "zenohd",
    "examples",
];

/// The first segments the root-less axis grades.
pub const ROOTLESS_SEGMENTS: [&str; 3] = ["hat", "api", "shm"];

/// The in-tree root of the zenoh-pico submodule.
pub const PICO_ROOT: &str = "vendor/zenoh-pico";

/// The comment leader an anchor may cross on either side of its `@`.
const LEADER: &str = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)";

/// The literal every zenoh-Rust form needs.
const RS: &[&str] = &[".rs"];
/// The literal every pico form needs: the root and its separator.
const PICO: &[&str] = &["vendor/zenoh-pico/"];
/// The literals the basename form needs.
const BASENAME: &[&str] = &[".rs:", ".c:", ".h:"];

/// Whether a text holds a literal some form needs (see the module doc, point 1).
static RELEVANT: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"\.rs|vendor/zenoh-pico/|\.[ch]:").expect("a fixed pattern")
});

/// `_PATH`: an upstream zenoh source path, root-anchored.
fn path_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", UPSTREAM_ROOTS.join("|"))
}

/// `_ROOTLESS_PATH`.
fn rootless_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", ROOTLESS_SEGMENTS.join("|"))
}

/// `_PICO_PATH` without its trailing look-ahead, which [`Form`] checks.
fn pico_path_pattern() -> String {
    format!(r"{}/[\w/.-]+\.(?:c|h|h\.in)", pyre::escape(PICO_ROOT))
}

/// One match: where it is in the text it was found in (bytes) and its groups.
#[derive(Clone, Debug)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    groups: Vec<String>,
}

impl Hit {
    /// `m.group(i)`.
    pub fn g(&self, i: usize) -> &str {
        self.groups.get(i).map_or("", String::as_str)
    }
}

/// An assertion checked after a match (see the module doc, point 3).
#[derive(Clone, Copy)]
enum After {
    None,
    /// `\b` after a word character: the next character is no word character.
    NotWord,
}

/// One of the script's compiled patterns, with how it is searched.
pub struct Form {
    re: Re,
    groups: usize,
    /// Whether no match crosses whitespace, so the form is searched token by token.
    token: bool,
    /// Literals one of which every match holds.
    needs: &'static [&'static str],
    after: After,
}

impl Form {
    fn new(pattern: &str, groups: usize, token: bool, needs: &'static [&'static str]) -> Form {
        Form {
            re: Re::new(pattern, pyre::NONE),
            groups,
            token,
            needs,
            after: After::None,
        }
    }

    fn wanted(&self, text: &str) -> bool {
        self.needs.iter().any(|need| text.contains(need))
    }

    /// `finditer` over `text`.
    pub fn finditer(&self, text: &str) -> Vec<Hit> {
        if !self.wanted(text) {
            return Vec::new();
        }
        if !self.token {
            return self.search_all(text, 0);
        }
        tokens(text)
            .into_iter()
            .filter(|(_, token)| self.wanted(token))
            .flat_map(|(at, token)| self.search_all(token, at))
            .collect()
    }

    /// Whether `finditer` finds anything.
    pub fn search(&self, text: &str) -> bool {
        !self.finditer(text).is_empty()
    }

    fn search_all(&self, text: &str, at: usize) -> Vec<Hit> {
        let hit = |m: &pyre::Caps<'_>, base: usize| Hit {
            start: at + base + m.start(),
            end: at + base + m.end(),
            groups: (0..=self.groups).map(|i| m.g(i).to_string()).collect(),
        };
        match self.after {
            After::None => self.re.finditer(text).iter().map(|m| hit(m, 0)).collect(),
            After::NotWord => {
                let mut out = Vec::new();
                let mut pos = 0;
                while pos <= text.len() {
                    let Some(m) = self.re.search(&text[pos..]) else {
                        break;
                    };
                    let (start, end) = (pos + m.start(), pos + m.end());
                    if text[end..].chars().next().is_some_and(is_word) {
                        pos = start + text[start..].chars().next().map_or(1, char::len_utf8);
                        continue;
                    }
                    out.push(hit(&m, pos));
                    pos = if end > start {
                        end
                    } else {
                        end + text[end..].chars().next().map_or(1, char::len_utf8)
                    };
                }
                out
            }
        }
    }

    /// `sub(lambda m: " " * len(m.group(0)), text)`.
    pub fn blank(&self, text: &str) -> String {
        blank_spans(text, &self.finditer(text))
    }
}

/// Whether Python's `\w` matches `c`.
fn is_word(c: char) -> bool {
    static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\w", pyre::NONE));
    let mut buf = [0u8; 4];
    WORD.fullmatch(c.encode_utf8(&mut buf)).is_some()
}

/// The whitespace-delimited tokens of `text` (`str.isspace`), with their byte offsets.
fn tokens(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if py::is_space(c) {
            if let Some(s) = start.take() {
                out.push((s, &text[s..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

/// `text` with each span of `hits` replaced by as many spaces as it has characters.
fn blank_spans(text: &str, hits: &[Hit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for hit in hits {
        out.push_str(&text[last..hit.start]);
        out.extend(std::iter::repeat_n(
            ' ',
            text[hit.start..hit.end].chars().count(),
        ));
        last = hit.end;
    }
    out.push_str(&text[last..]);
    out
}

/// `LINE_CITE`: `path:N`.
pub static LINE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({}):(\d+)", path_pattern()),
        2,
        true,
        RS,
    )
});

/// `ANCHOR_CITE`: `` `path` @ `needle` ``.
pub static ANCHOR_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`{LEADER}@{LEADER}`([^`\n]{{1,200}})`",
            path_pattern()
        ),
        2,
        false,
        RS,
    )
});

/// `BARE_CITE`: a path, neither anchored nor with a line.
pub static BARE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({})(?!:\d)", path_pattern()),
        1,
        true,
        RS,
    )
});

/// `GONE_CITE`: `` `path` @ REMOVED ``.
pub static GONE_CITE: LazyLock<Form> = LazyLock::new(|| {
    let mut form = Form::new(
        r"`((?:[\w.-]+/)+[\w.-]+\.rs)`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*REMOVED",
        1,
        false,
        RS,
    );
    form.after = After::NotWord;
    form
});

/// `ABSENT_CITE`: `` `path` @ ABSENT `needle` ``.
pub static ABSENT_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*ABSENT\s*`([^`\n]{{1,200}})`",
            path_pattern()
        ),
        2,
        false,
        RS,
    )
});

/// `ROOTLESS_LINE_CITE`.
pub static ROOTLESS_LINE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({}):(\d+)", rootless_pattern()),
        2,
        true,
        RS,
    )
});

/// `ROOTLESS_BARE_CITE`.
pub static ROOTLESS_BARE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({})(?!:\d)", rootless_pattern()),
        1,
        true,
        RS,
    )
});

/// `_ANY_TOKEN`: any path-like token, by its first segment.
pub static ANY_TOKEN: LazyLock<Form> =
    LazyLock::new(|| Form::new(r"(?<![\w/.-])(\w[\w-]*)/[\w/.-]+\.rs", 1, true, RS));

/// `PICO_ANCHOR_CITE` (its look-ahead is always true before the backtick that follows it).
pub static PICO_ANCHOR_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`{LEADER}@{LEADER}`([^`\n]{{1,200}})`",
            pico_path_pattern()
        ),
        2,
        false,
        PICO,
    )
});

/// `PICO_LINE_CITE`.
pub static PICO_LINE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(r"(?<![\w/.-])({}(?![\w-]|\.\w)):(\d+)", pico_path_pattern()),
        2,
        true,
        PICO,
    )
});

/// `PICO_BARE_CITE`.
pub static PICO_BARE_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"(?<![\w/.-])({}(?![\w-]|\.\w))(?!:\d)",
            pico_path_pattern()
        ),
        1,
        true,
        PICO,
    )
});

/// `BASENAME_LINE_CITE`: a file name with a line and no directory.
pub static BASENAME_LINE_CITE: LazyLock<Form> =
    LazyLock::new(|| Form::new(r"(?<![\w/.-])([\w-]+\.(?:rs|c|h)):(\d+)", 2, true, BASENAME));

/// `RESOLVED_FORMS`, in its order.
pub fn resolved_forms() -> [&'static Form; 7] {
    [
        &GONE_CITE,
        &ABSENT_CITE,
        &ANCHOR_CITE,
        &LINE_CITE,
        &BARE_CITE,
        &ROOTLESS_LINE_CITE,
        &ROOTLESS_BARE_CITE,
    ]
}

/// The spans of `text` (bytes) the resolving arm grades against the pin, sorted.
pub fn resolved_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = resolved_forms()
        .iter()
        .flat_map(|form| form.finditer(text))
        .map(|hit| (hit.start, hit.end))
        .collect();
    spans.sort();
    spans
}

/// `toml_decoded`: each TOML basic string's escapes replaced by the characters they stand for,
/// everything else (comments, literal strings, keys, the delimiters) as written.
pub fn toml_decoded(text: &str) -> String {
    let b = text.as_bytes();
    let n = b.len();
    let at = |i: usize, s: &str| b[i.min(n)..].starts_with(s.as_bytes());
    let find = |from: usize, s: &str| text[from.min(n)..].find(s).map(|i| i + from.min(n));
    let mut out = String::with_capacity(n);
    let mut i = 0;
    while i < n {
        match b[i] {
            b'#' => {
                let end = find(i, "\n").unwrap_or(n);
                out.push_str(&text[i..end]);
                i = end;
            }
            b'\'' => {
                let delim = if at(i, "'''") { "'''" } else { "'" };
                let end = find(i + delim.len(), delim).map_or(n, |e| e + delim.len());
                out.push_str(&text[i..end]);
                i = end;
            }
            b'"' => {
                let multi = at(i, "\"\"\"");
                let delim = if multi { "\"\"\"" } else { "\"" };
                out.push_str(delim);
                i += delim.len();
                while i < n && !at(i, delim) {
                    let ch = b[i];
                    if ch == b'\n' && !multi {
                        break;
                    }
                    if ch == b'\\' && i + 1 < n {
                        let esc = b[i + 1];
                        let simple = match esc {
                            b'b' => Some('\u{8}'),
                            b't' => Some('\t'),
                            b'n' => Some('\n'),
                            b'f' => Some('\u{c}'),
                            b'r' => Some('\r'),
                            b'"' => Some('"'),
                            b'\\' => Some('\\'),
                            _ => None,
                        };
                        if let Some(c) = simple {
                            out.push(c);
                            i += 2;
                            continue;
                        }
                        let width = match esc {
                            b'u' => 4,
                            b'U' => 8,
                            _ => 0,
                        };
                        let digits = &b[(i + 2).min(n)..(i + 2 + width).min(n)];
                        if width > 0
                            && digits.len() == width
                            && digits.iter().all(u8::is_ascii_hexdigit)
                        {
                            let hex = std::str::from_utf8(digits).expect("ASCII hex digits");
                            let code = u32::from_str_radix(hex, 16).expect("hex digits");
                            if code <= 0x10FFFF {
                                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                                i += 2 + width;
                                continue;
                            }
                        }
                        if multi && b" \t\r\n".contains(&esc) {
                            i += 1;
                            while i < n && b" \t\r\n".contains(&b[i]) {
                                i += 1;
                            }
                            continue;
                        }
                    }
                    let len = text[i..].chars().next().map_or(1, char::len_utf8);
                    out.push_str(&text[i..i + len]);
                    i += len;
                }
                if multi {
                    while at(i, "\"\"\"\"") {
                        out.push('"');
                        i += 1;
                    }
                }
                if at(i, delim) {
                    out.push_str(delim);
                    i += delim.len();
                }
            }
            _ => {
                let len = text[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&text[i..i + len]);
                i += len;
            }
        }
    }
    out
}

/// `PurePath(rel).suffix`.
fn suffix(rel: &str) -> &str {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[i..],
        _ => "",
    }
}

/// `cited_text` of a file whose text `read_text` gives as `raw`: a TOML file's basic strings
/// decoded, every other file as written.
pub fn cited_text(rel: &str, raw: &str) -> String {
    let text = py::universal_newlines(raw);
    if suffix(rel) == ".toml" {
        toml_decoded(&text)
    } else {
        text
    }
}

/// A file as its citations are read: its path and its cited text.
#[derive(Clone, Debug)]
pub struct Cited {
    pub rel: String,
    pub text: String,
}

impl Cited {
    /// The file at `rel` whose `read_text` is `raw`.
    pub fn new(rel: &str, raw: &str) -> Cited {
        Cited {
            rel: rel.to_string(),
            text: cited_text(rel, raw),
        }
    }

    /// The file read from `bytes`, or none when its text holds no literal any form needs, which
    /// is a file every pass reads nothing from.
    pub fn of_bytes(rel: &str, bytes: &[u8]) -> Option<Cited> {
        let toml = suffix(rel) == ".toml";
        if !toml && !RELEVANT.is_match(bytes) {
            return None;
        }
        let cited = Cited::new(rel, &py::decode_replace(bytes));
        (!toml || RELEVANT.is_match(cited.text.as_bytes())).then_some(cited)
    }
}

/// The components of a path as `PurePosixPath` keeps them: no empty one, no `.`.
fn parts(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// `a / b` of two relative paths, as a relative path ("" for none).
fn rel_join(a: &str, b: &str) -> String {
    let mut all = parts(a);
    all.extend(parts(b));
    all.join("/")
}

/// `.as_posix()` of a relative path.
fn posix(rel: &str) -> String {
    if rel.is_empty() {
        ".".to_string()
    } else {
        rel.to_string()
    }
}

/// `str(PurePosixPath(path))`.
pub fn pathlib_str(path: &str) -> String {
    let lead = if path.starts_with("//") && !path.starts_with("///") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    let body = parts(path).join("/");
    if lead.is_empty() && body.is_empty() {
        ".".to_string()
    } else {
        format!("{lead}{body}")
    }
}

/// `str(PurePosixPath(path).parent)`.
fn pathlib_parent(path: &str) -> String {
    let path = pathlib_str(path);
    match path.rfind('/') {
        None => ".".to_string(),
        Some(i) if path[..i].chars().all(|c| c == '/') => path[..=i].to_string(),
        Some(i) => path[..i].to_string(),
    }
}

/// A text as `read_text(errors="replace")` gives it: lossy UTF-8, universal newlines.
fn read_text(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|bytes| py::universal_newlines(&py::decode_replace(&bytes)))
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

fn is_dir(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_dir())
}

fn lexists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// A pinned upstream checkout: walked once for the directories `glob("**/...")` visits, each
/// file read at most once.
pub struct Pin {
    root: PathBuf,
    shown: String,
    dirs: OnceLock<Vec<String>>,
    texts: Mutex<HashMap<String, Arc<str>>>,
}

impl Pin {
    /// The checkout at `path`, shown as `str(Path(path))`.
    pub fn at(path: &str) -> Pin {
        let shown = pathlib_str(path);
        Pin {
            root: PathBuf::from(&shown),
            shown,
            dirs: OnceLock::new(),
            texts: Mutex::new(HashMap::new()),
        }
    }

    /// `str(ref)`.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// `ref / rel`.
    fn path(&self, rel: &str) -> PathBuf {
        let rel = parts(rel).join("/");
        if rel.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        }
    }

    /// `(ref / rel).is_file()`.
    pub fn is_file(&self, rel: &str) -> bool {
        is_file(&self.path(rel))
    }

    /// `(ref / rel).read_text(errors="replace")`.
    pub fn text(&self, rel: &str) -> Arc<str> {
        let key = parts(rel).join("/");
        let mut texts = self.texts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(text) = texts.get(&key) {
            return Arc::clone(text);
        }
        let text: Arc<str> = read_text(&self.path(&key)).unwrap_or_default().into();
        texts.insert(key, Arc::clone(&text));
        text
    }

    /// The number of lines `str.splitlines` finds in the file.
    pub fn nlines(&self, rel: &str) -> usize {
        py::splitlines(&self.text(rel)).len()
    }

    /// The directories `glob("**/...")` starts from, relative ("" for the root), in its order.
    fn dirs(&self) -> &[String] {
        self.dirs.get_or_init(|| {
            let mut out = vec![String::new()];
            if is_dir(&self.root) {
                walk(&self.root, "", &mut out);
            }
            out
        })
    }

    /// `[p.relative_to(ref).as_posix() for p in ref.glob("**/" + path)]`, `path` a pattern of no
    /// wildcard.
    pub fn glob(&self, path: &str) -> Vec<String> {
        let comps = parts(path);
        let mut hits = Vec::new();
        if comps.is_empty() {
            return hits;
        }
        for dir in self.dirs() {
            let mut cur = dir.clone();
            let mut found = true;
            for (i, comp) in comps.iter().enumerate() {
                let next = if cur.is_empty() {
                    comp.to_string()
                } else {
                    format!("{cur}/{comp}")
                };
                if *comp != ".." {
                    let at = self.root.join(&next);
                    let last = i + 1 == comps.len();
                    if !lexists(&at) || (!last && !is_dir(&at)) {
                        found = false;
                        break;
                    }
                }
                cur = next;
            }
            if found {
                hits.push(cur);
            }
        }
        hits
    }

    /// The names of the root's directories that are not hidden.
    pub fn top_dirs(&self) -> BTreeSet<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return BTreeSet::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| is_dir(&entry.path()))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with('.'))
            .collect()
    }
}

/// `Path.walk(follow_symlinks=False)` as `glob("**")` takes it: each directory's subdirectories,
/// in the order the directory lists them, when the walk reaches it, depth first.
fn walk(root: &Path, rel: &str, out: &mut Vec<String>) {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let kids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            }
        })
        .collect();
    out.extend(kids.iter().cloned());
    for kid in &kids {
        walk(root, kid, out);
    }
}

/// `int(digits)` of a `\d+` match, as the decimal Python prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PyInt(String);

impl PyInt {
    pub fn parse(digits: &str) -> PyInt {
        let value: String = digits
            .chars()
            .map(|c| char::from(b'0' + digit_value(c)))
            .collect();
        let value = value.trim_start_matches('0');
        PyInt(if value.is_empty() { "0" } else { value }.to_string())
    }

    /// Whether the number is greater than `n`.
    pub fn exceeds(&self, n: usize) -> bool {
        let n = n.to_string();
        self.0.len() > n.len() || (self.0.len() == n.len() && self.0 > n)
    }
}

impl std::fmt::Display for PyInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value of a decimal digit of any script: Unicode places each script's digits zero to nine
/// in a row, so it is the distance from the start of the run, modulo ten.
fn digit_value(c: char) -> u8 {
    static DECIMAL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\d", pyre::NONE));
    if let Some(d) = c.to_digit(10) {
        return d as u8;
    }
    let decimal = |c: char| {
        let mut buf = [0u8; 4];
        DECIMAL.fullmatch(c.encode_utf8(&mut buf)).is_some()
    };
    let mut start = c as u32;
    while let Some(prev) = start.checked_sub(1).and_then(char::from_u32) {
        if !decimal(prev) {
            break;
        }
        start -= 1;
    }
    ((c as u32 - start) % 10) as u8
}

/// What `scan` counts, one bucket per field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub anchored: usize,
    pub line: usize,
    pub bare: usize,
    pub rootless_line: usize,
    pub rootless_bare: usize,
    pub rootless_stale_line: usize,
    pub gone: usize,
    pub absent: usize,
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        self.anchored += other.anchored;
        self.line += other.line;
        self.bare += other.bare;
        self.rootless_line += other.rootless_line;
        self.rootless_bare += other.rootless_bare;
        self.rootless_stale_line += other.rootless_stale_line;
        self.gone += other.gone;
        self.absent += other.absent;
    }

    /// The dict's `repr`.
    pub fn repr(&self) -> String {
        format!(
            "{{'anchored': {}, 'line': {}, 'bare': {}, 'rootless_line': {}, 'rootless_bare': {}, \
             'rootless_stale_line': {}, 'gone': {}, 'absent': {}}}",
            self.anchored,
            self.line,
            self.bare,
            self.rootless_line,
            self.rootless_bare,
            self.rootless_stale_line,
            self.gone,
            self.absent
        )
    }
}

/// What `scan_pico` counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PicoCounts {
    pub anchored: usize,
    pub line: usize,
    pub bare: usize,
}

impl PicoCounts {
    pub fn total(&self) -> usize {
        self.anchored + self.line + self.bare
    }

    /// The dict's `repr`.
    pub fn repr(&self) -> String {
        format!(
            "{{'anchored': {}, 'line': {}, 'bare': {}}}",
            self.anchored, self.line, self.bare
        )
    }
}

/// One citation that does not hold, in the file `where_`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub where_: String,
    pub detail: String,
}

impl Finding {
    fn new(where_: &str, detail: String) -> Finding {
        Finding {
            where_: where_.to_string(),
            detail,
        }
    }

    /// The named tuple's `repr`.
    pub fn repr(&self) -> String {
        format!(
            "Finding(where={}, detail={})",
            py::py_repr_str(&self.where_),
            py::py_repr_str(&self.detail)
        )
    }
}

/// `repr` of a list of findings.
fn findings_repr(findings: &[Finding]) -> String {
    let items: Vec<String> = findings.iter().map(Finding::repr).collect();
    format!("[{}]", items.join(", "))
}

/// Each declared segment's directories at the pin, relative ("" for the root), sorted.
pub type RootlessLoc = BTreeMap<String, Vec<String>>;

/// `f(item)` of every item, in their order, over the machine's cores.
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len());
    if workers <= 1 {
        return items.iter().map(&f).collect();
    }
    let chunk = items.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(&f).collect::<Vec<R>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| match handle.join() {
                Ok(part) => part,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    })
}

/// `scan`: every occurrence of the zenoh-Rust forms, in exactly one bucket, and the findings.
///
/// `pin` resolves the anchored, line and bare forms; `rootless_loc` (which needs `pin`) adds the
/// removal and absence markers and the root-less axis. With neither, only the counts are made: the
/// form arm.
pub fn scan(
    files: &[Cited],
    pin: Option<&Pin>,
    rootless_loc: Option<&RootlessLoc>,
) -> (Counts, Vec<Finding>) {
    let per_file = par_map(files, |file| {
        scan_file(&file.rel, &file.text, pin, rootless_loc)
    });
    let mut counts = Counts::default();
    let mut findings = Vec::new();
    for (c, f) in per_file {
        counts.add(&c);
        findings.extend(f);
    }
    (counts, findings)
}

fn scan_file(
    rel: &str,
    text: &str,
    pin: Option<&Pin>,
    rootless_loc: Option<&RootlessLoc>,
) -> (Counts, Vec<Finding>) {
    let mut counts = Counts::default();
    let mut findings = Vec::new();
    let resolving = pin.zip(rootless_loc);

    let gone = GONE_CITE.finditer(text);
    for m in &gone {
        counts.gone += 1;
        let path = m.g(1);
        let Some((pin, _)) = resolving else {
            continue;
        };
        if let Some(hit) = pin.glob(path).first() {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{path}` is marked @ REMOVED, but the pin HAS it at `{hit}`. The sentence \
                     asserts an absence that is no longer true -- upstream brought the path back, \
                     so re-read the claim (it is now an ordinary citation, or it is wrong)"
                ),
            ));
        }
    }
    let text = blank_spans(text, &gone);

    let absent = ABSENT_CITE.finditer(&text);
    for m in &absent {
        counts.absent += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some((pin, _)) = resolving else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{path}` is marked @ ABSENT, but the pin has no such file at all. That claim \
                     is about a path which is GONE, and the marker for it is @ REMOVED -- this one \
                     asserts that a file WHICH EXISTS no longer carries a needle"
                ),
            ));
        } else if pin.text(path).contains(needle) {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{needle}` is BACK in `{path}` at the pin, so the sentence asserting its \
                     absence has stopped being true. A residual withdrawn because upstream dropped \
                     this is live again -- re-read the claim, do not delete the marker"
                ),
            ));
        }
    }
    let text = blank_spans(&text, &absent);

    let anchored = ANCHOR_CITE.finditer(&text);
    for m in &anchored {
        counts.anchored += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::new(
                rel,
                format!("anchor cites `{path}`, which does not exist at the pin"),
            ));
        } else if !pin.text(path).contains(needle) {
            findings.push(Finding::new(
                rel,
                format!("anchor `{needle}` does not occur in `{path}` at the pin"),
            ));
        }
    }
    let rest = blank_spans(&text, &anchored);

    for m in LINE_CITE.finditer(&rest) {
        counts.line += 1;
        let (path, n) = (m.g(1), PyInt::parse(m.g(2)));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::new(
                rel,
                format!("`{path}:{n}` names a file that is gone at the pin"),
            ));
        } else if n.exceeds(pin.nlines(path)) {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{path}:{n}` is past the end of that file ({} lines) at the pin",
                    pin.nlines(path)
                ),
            ));
        }
    }
    for m in ROOTLESS_LINE_CITE.finditer(&rest) {
        counts.rootless_line += 1;
        let n = PyInt::parse(m.g(2));
        let (got, stale) = rootless_finding(rel, m.g(1), Some(&n), resolving);
        findings.extend(got);
        counts.rootless_stale_line += stale;
    }
    let without_lines = ROOTLESS_LINE_CITE.blank(&LINE_CITE.blank(&rest));
    for m in BARE_CITE.finditer(&without_lines) {
        counts.bare += 1;
        let path = m.g(1);
        if pin.is_some_and(|pin| !pin.is_file(path)) {
            findings.push(Finding::new(
                rel,
                format!("`{path}` names a file that is gone at the pin"),
            ));
        }
    }
    for m in ROOTLESS_BARE_CITE.finditer(&without_lines) {
        counts.rootless_bare += 1;
        let (got, _) = rootless_finding(rel, m.g(1), None, resolving);
        findings.extend(got);
    }
    (counts, findings)
}

/// `_rootless_finding`: resolve one root-less citation; its findings and whether its line is
/// stale (1) or not (0).
fn rootless_finding(
    rel: &str,
    path: &str,
    n: Option<&PyInt>,
    resolving: Option<(&Pin, &RootlessLoc)>,
) -> (Vec<Finding>, usize) {
    let Some((pin, loc)) = resolving else {
        return (Vec::new(), 0);
    };
    let seg = path.split('/').next().unwrap_or(path);
    let bases: &[String] = loc.get(seg).map_or(&[][..], Vec::as_slice);
    let shown = match n {
        Some(n) => format!("`{path}`:{n}"),
        None => format!("`{path}`"),
    };
    let hits: Vec<&String> = bases
        .iter()
        .filter(|base| pin.is_file(&rel_join(base, path)))
        .collect();
    if hits.len() > 1 {
        let where_: Vec<String> = hits.iter().map(|h| format!("`{}`", posix(h))).collect();
        return (
            vec![Finding::new(
                rel,
                format!(
                    "{shown} is root-less and the pin carries that file under {} of `{seg}/`'s \
                     directories ({}), so this citation does not say which one it means. Write it \
                     with its root, in the `path` @ `needle` form",
                    hits.len(),
                    where_.join(", ")
                ),
            )],
            0,
        );
    }
    let Some(hit) = hits.first() else {
        if bases.is_empty() {
            return (
                vec![Finding::new(
                    rel,
                    format!(
                        "{shown} is root-less under declared segment `{seg}/`, which is not a \
                         directory at the pin at all -- the declaration has no subject there and \
                         nothing can resolve under it"
                    ),
                )],
                0,
            );
        }
        let tried: Vec<String> = bases.iter().map(|b| format!("`{}`", posix(b))).collect();
        return (
            vec![Finding::new(
                rel,
                format!(
                    "{shown} is root-less and exists under none of `{seg}/`'s {} director{} at \
                     the pin ({})",
                    bases.len(),
                    if bases.len() == 1 { "y" } else { "ies" },
                    tried.join(", ")
                ),
            )],
            0,
        );
    };
    let full = rel_join(hit, path);
    match n {
        Some(n) if n.exceeds(pin.nlines(&full)) => (Vec::new(), 1),
        _ => (Vec::new(), 0),
    }
}

/// What the pico axis can resolve against in one tree.
#[derive(Clone, Debug)]
pub struct PicoCheckout {
    /// The submodule's checkout, when it is at the commit the tree records.
    pub dir: Option<PathBuf>,
    /// Whether the tree records the submodule at all.
    pub recorded: bool,
    /// Why there is no checkout to resolve against.
    pub why: String,
}

impl PicoCheckout {
    /// A tree that records no submodule.
    pub fn unrecorded() -> PicoCheckout {
        PicoCheckout {
            dir: None,
            recorded: false,
            why: format!("this tree records no {PICO_ROOT} submodule"),
        }
    }
}

/// `pico_checkout`: the submodule checkout the pico axis resolves against, used only at the
/// commit the index records for it.
pub fn pico_checkout(root: &Path) -> PicoCheckout {
    let staged: Vec<String> = git::git(root, &["ls-files", "-s", "--", PICO_ROOT])
        .map(|out| {
            py::split_ws(&py::decode_replace(&out))
                .into_iter()
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    if staged.len() < 2 || staged[0] != "160000" {
        return PicoCheckout::unrecorded();
    }
    let sub = root.join(PICO_ROOT);
    let none = |why: String| PicoCheckout {
        dir: None,
        recorded: true,
        why,
    };
    if !sub.join(".git").exists() {
        return none(format!("{PICO_ROOT} is not checked out here"));
    }
    let Ok(head) = git::git_line(&sub, &["rev-parse", "HEAD"]) else {
        return none(format!("{PICO_ROOT} has no readable HEAD"));
    };
    if head != staged[1] {
        let short = |s: &str| s.chars().take(10).collect::<String>();
        return none(format!(
            "{PICO_ROOT} is checked out at {} and this tree records {}",
            short(&head),
            short(&staged[1])
        ));
    }
    PicoCheckout {
        dir: Some(sub),
        recorded: true,
        why: String::new(),
    }
}

/// The submodule's sources as the pico axis reads them, each once.
struct PicoSource<'a> {
    dir: Option<&'a Path>,
    cache: Mutex<HashMap<String, Option<Arc<str>>>>,
}

impl PicoSource<'_> {
    fn get(&self, path: &str) -> Option<Arc<str>> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(found) = cache.get(path) {
            return found.clone();
        }
        let found = self.dir.and_then(|dir| {
            let tail: String = path.chars().skip(PICO_ROOT.chars().count() + 1).collect();
            let file = dir.join(tail);
            if is_file(&file) {
                read_text(&file).map(Arc::from)
            } else {
                None
            }
        });
        cache.insert(path.to_string(), found.clone());
        found
    }
}

/// `scan_pico`: the pico axis, every occurrence in one of three buckets and, when `pico_dir` is
/// the submodule's checkout, a finding for each citation it does not support.
pub fn scan_pico(files: &[Cited], pico_dir: Option<&Path>) -> (PicoCounts, Vec<Finding>) {
    let source = PicoSource {
        dir: pico_dir,
        cache: Mutex::new(HashMap::new()),
    };
    let resolving = pico_dir.is_some();
    let per_file = par_map(files, |file| {
        let rel = file.rel.as_str();
        let mut counts = PicoCounts::default();
        let mut findings = Vec::new();
        let anchors = PICO_ANCHOR_CITE.finditer(&file.text);
        for m in &anchors {
            counts.anchored += 1;
            if !resolving {
                continue;
            }
            match source.get(m.g(1)) {
                None => findings.push(Finding::new(
                    rel,
                    format!(
                        "anchor cites `{}`, which the submodule does not have",
                        m.g(1)
                    ),
                )),
                Some(body) if !body.contains(m.g(2)) => findings.push(Finding::new(
                    rel,
                    format!(
                        "anchor `{}` does not occur in `{}` at the submodule's commit",
                        m.g(2),
                        m.g(1)
                    ),
                )),
                Some(_) => {}
            }
        }
        let rest = blank_spans(&file.text, &anchors);
        for m in PICO_LINE_CITE.finditer(&rest) {
            counts.line += 1;
            if !resolving {
                continue;
            }
            match source.get(m.g(1)) {
                None => findings.push(Finding::new(
                    rel,
                    format!(
                        "`{}:{}` names a file the submodule does not have",
                        m.g(1),
                        m.g(2)
                    ),
                )),
                Some(body) => {
                    let lines = py::splitlines(&body).len();
                    if PyInt::parse(m.g(2)).exceeds(lines) {
                        findings.push(Finding::new(
                            rel,
                            format!(
                                "`{}:{}` is past the end of that file ({lines} lines) at the \
                                 submodule's commit",
                                m.g(1),
                                m.g(2)
                            ),
                        ));
                    }
                }
            }
        }
        for m in PICO_BARE_CITE.finditer(&PICO_LINE_CITE.blank(&rest)) {
            counts.bare += 1;
            if resolving && source.get(m.g(1)).is_none() {
                findings.push(Finding::new(
                    rel,
                    format!("`{}` names a file the submodule does not have", m.g(1)),
                ));
            }
        }
        (counts, findings)
    });
    let mut counts = PicoCounts::default();
    let mut findings = Vec::new();
    for (c, f) in per_file {
        counts.anchored += c.anchored;
        counts.line += c.line;
        counts.bare += c.bare;
        findings.extend(f);
    }
    (counts, findings)
}

/// `scan_basenames`: the basename line citations whose file name is not in `names`.
pub fn scan_basenames(files: &[Cited], names: &HashSet<String>) -> usize {
    par_map(files, |file| {
        BASENAME_LINE_CITE
            .finditer(&file.text)
            .iter()
            .filter(|m| !names.contains(m.g(1)))
            .count()
    })
    .into_iter()
    .sum()
}

/// `pico_verdict`: the exit code and the refusals of the pico and basename axes, read against
/// `budgets`.
pub fn pico_verdict(
    counts: &PicoCounts,
    findings: &[Finding],
    basenames: usize,
    recorded: bool,
    budgets: &Budgets,
) -> (u8, Vec<String>) {
    let mut refusals = Vec::new();
    if recorded && counts.total() == 0 {
        refusals.push(format!(
            "this tree records the {PICO_ROOT} submodule and the pico axis found ZERO citations of \
             it -- the pattern stopped matching, which a green run would hide"
        ));
    }
    if recorded && counts.anchored == 0 {
        refusals.push(
            "no pico citation uses the anchored form, so the half of the pico axis that RESOLVES \
             a needle has no subject and could never fail"
                .to_string(),
        );
    }
    for f in findings {
        refusals.push(format!("{}: {}", f.where_, f.detail));
    }
    for (name, got, budget) in [
        ("pico line-form", counts.line, budgets.pico_line),
        ("pico bare", counts.bare, budgets.pico_bare),
        (
            "foreign basename line-form",
            basenames,
            budgets.basename_line,
        ),
    ] {
        if got > budget {
            refusals.push(format!(
                "{got} {name} citation(s), budget {budget}. This commit ADDED one. Write it as \
                 `<rooted path>` @ `<needle>`; never raise the budget."
            ));
        } else if got < budget {
            refusals.push(format!(
                "{got} {name} citation(s), budget {budget}. This commit REMOVED one (or, for a \
                 basename, tracked a file of that name): lower the budget to {got} in this same \
                 commit so the ratchet holds."
            ));
        }
    }
    (u8::from(!refusals.is_empty()), refusals)
}

/// `own_directory_names`: every directory component of the given paths.
pub fn own_directory_names<S: AsRef<str>>(files: &[S]) -> HashSet<String> {
    let mut own = HashSet::new();
    for file in files {
        let comps = parts(file.as_ref());
        if let Some((_, dirs)) = comps.split_last() {
            own.extend(dirs.iter().map(|d| d.to_string()));
        }
    }
    own
}

/// `rootless_candidate_teachers`: each first segment a root-less citation could start with, and
/// the files whose rooted citations teach it. `own_dirs` is [`own_directory_names`] of the
/// tracked files.
pub fn rootless_candidate_teachers(
    files: &[Cited],
    own_dirs: &HashSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let per_file = par_map(files, |file| {
        let mut segs = BTreeSet::new();
        for form in [&*BARE_CITE, &*LINE_CITE, &*ANCHOR_CITE] {
            for m in form.finditer(&file.text) {
                let comps = parts(m.g(1));
                if let Some((_, dirs)) = comps.split_last() {
                    for seg in dirs {
                        if !own_dirs.contains(*seg) && !UPSTREAM_ROOTS.contains(seg) {
                            segs.insert(seg.to_string());
                        }
                    }
                }
            }
        }
        segs
    });
    let mut teachers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (file, segs) in files.iter().zip(per_file) {
        for seg in segs {
            teachers.entry(seg).or_default().insert(file.rel.clone());
        }
    }
    teachers
        .into_iter()
        .map(|(seg, rels)| (seg, rels.into_iter().collect()))
        .collect()
}

/// `rootless_candidates`.
pub fn rootless_candidates(files: &[Cited], own_dirs: &HashSet<String>) -> BTreeSet<String> {
    rootless_candidate_teachers(files, own_dirs)
        .into_keys()
        .collect()
}

/// Per first segment, how many path-like tokens begin with it in each file.
pub type ByFile = BTreeMap<String, BTreeMap<String, usize>>;

/// `segment_occurrences_by_file`: a path marked `@ REMOVED` is excluded.
pub fn segment_occurrences_by_file(files: &[Cited]) -> ByFile {
    let per_file = par_map(files, |file| {
        let text = GONE_CITE.blank(&file.text);
        let mut segs: BTreeMap<String, usize> = BTreeMap::new();
        for m in ANY_TOKEN.finditer(&text) {
            *segs.entry(m.g(1).to_string()).or_default() += 1;
        }
        segs
    });
    let mut by_seg = ByFile::new();
    for (file, segs) in files.iter().zip(per_file) {
        for (seg, n) in segs {
            *by_seg
                .entry(seg)
                .or_default()
                .entry(file.rel.clone())
                .or_default() += n;
        }
    }
    by_seg
}

/// `first_segment_occurrences`.
pub fn first_segment_occurrences(files: &[Cited]) -> BTreeMap<String, usize> {
    segment_occurrences_by_file(files)
        .into_iter()
        .map(|(seg, per)| (seg, per.values().sum()))
        .collect()
}

/// `rootless_residue_by_segment`: every undeclared candidate with a root-less token under it.
pub fn rootless_residue_by_segment(
    files: &[Cited],
    own_dirs: &HashSet<String>,
) -> BTreeMap<String, usize> {
    let candidates = rootless_candidates(files, own_dirs);
    let tally = first_segment_occurrences(files);
    candidates
        .into_iter()
        .filter(|seg| !ROOTLESS_SEGMENTS.contains(&seg.as_str()))
        .filter_map(|seg| {
            let n = tally.get(&seg).copied().unwrap_or(0);
            (n > 0).then_some((seg, n))
        })
        .collect()
}

/// `rootless_undeclared`.
pub fn rootless_undeclared(files: &[Cited], own_dirs: &HashSet<String>) -> usize {
    rootless_residue_by_segment(files, own_dirs).values().sum()
}

/// `residue_ratchet_report`: one refusal paragraph per segment whose residue differs from its
/// row.
pub fn residue_ratchet_report(
    budget: &BTreeMap<String, usize>,
    measured: &BTreeMap<String, usize>,
    teachers: &BTreeMap<String, Vec<String>>,
    by_file: &ByFile,
    declared: &[&str],
    budget_name: &str,
) -> Vec<String> {
    let where_ = |seg: &str| -> String {
        let Some(per) = by_file.get(seg).filter(|per| !per.is_empty()) else {
            return "(no file holds one any more)".to_string();
        };
        let mut top: Vec<(&String, &usize)> = per.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let shown: Vec<String> = top
            .iter()
            .take(4)
            .map(|(f, n)| format!("{f} x{n}"))
            .collect();
        let mut out = shown.join(", ");
        if top.len() > 4 {
            out.push_str(&format!(" and {} more file(s)", top.len() - 4));
        }
        out
    };
    let taught_by = |seg: &str| -> String {
        let files = teachers.get(seg).map_or(&[][..], Vec::as_slice);
        if files.is_empty() {
            return "no rooted citation".to_string();
        }
        let mut out = files.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if files.len() > 3 {
            out.push_str(&format!(" and {} more", files.len() - 3));
        }
        out
    };
    let segs: BTreeSet<&String> = budget.keys().chain(measured.keys()).collect();
    let mut out = Vec::new();
    for seg in segs {
        let want = budget.get(seg).copied().unwrap_or(0);
        let got = measured.get(seg).copied().unwrap_or(0);
        if want == got {
            continue;
        }
        if declared.contains(&seg.as_str()) {
            out.push(format!(
                "segment `{seg}` is DECLARED in ROOTLESS_SEGMENTS, so its occurrences are graded \
                 by the line and bare budgets and have no residue row: delete its row from \
                 {budget_name}."
            ));
        } else if !budget.contains_key(seg) {
            out.push(format!(
                "NEW candidate segment `{seg}`: {got} root-less occurrence(s) now count and the \
                 budget has no row for it. A segment becomes a candidate when a ROOTED citation \
                 names a directory of that name -- here {} -- so these tokens may have been in \
                 the tree all along and merely become VISIBLE; they sit in {}. The exposing \
                 citation and the tokens are usually in different files, so the commit's own \
                 text is not the place to look. Give each token its root in the `path` @ \
                 `needle` form, and repeat until no new segment appears (rooting them can \
                 expose the next segment -- the repair is a fixed point). Adding the row is not \
                 the repair.",
                taught_by(seg),
                where_(seg)
            ));
        } else if got == 0 && !measured.contains_key(seg) {
            out.push(format!(
                "segment `{seg}` has a budget of {want} but no root-less occurrence under it \
                 counts any more -- it is no longer a candidate (the last rooted citation that \
                 taught it is gone) or every token was given its root: delete its row from \
                 {budget_name}."
            ));
        } else if got > want {
            out.push(format!(
                "segment `{seg}` grew from {want} to {got} root-less occurrence(s): one was \
                 written under a segment this axis already knows. They sit in {}. Give the new \
                 one its root, in the `path` @ `needle` form; never raise the row.",
                where_(seg)
            ));
        } else {
            out.push(format!(
                "segment `{seg}` fell from {want} to {got} root-less occurrence(s), which is the \
                 direction we want: set its row in {budget_name} to {got} in this same commit so \
                 the ratchet holds."
            ));
        }
    }
    out
}

/// `upstream_roots_missing`: top-level directories of the pin this tree cites but
/// [`UPSTREAM_ROOTS`] omits.
pub fn upstream_roots_missing(files: &[Cited], pin: &Pin) -> BTreeSet<String> {
    let undeclared: Vec<String> = pin
        .top_dirs()
        .into_iter()
        .filter(|d| !UPSTREAM_ROOTS.contains(&d.as_str()))
        .collect();
    if undeclared.is_empty() {
        return BTreeSet::new();
    }
    let alternatives: Vec<String> = undeclared.iter().map(|d| pyre::escape(d)).collect();
    // A name with whitespace in it is a match that crosses whitespace.
    let token = !undeclared.iter().any(|d| d.chars().any(py::is_space));
    let form = Form::new(
        &format!(r"(?<![\w/.-])({})/[\w/.-]+\.rs", alternatives.join("|")),
        1,
        token,
        RS,
    );
    par_map(files, |file| {
        form.finditer(&file.text)
            .into_iter()
            .map(|m| m.g(1).to_string())
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

/// `rootless_locations`: every directory the pin gives each declared segment.
pub fn rootless_locations(pin: &Pin) -> RootlessLoc {
    let mut out = RootlessLoc::new();
    for seg in ROOTLESS_SEGMENTS {
        let mut bases: Vec<String> = pin
            .dirs()
            .iter()
            .filter(|dir| {
                let at = pin.root.join(rel_join(dir, seg));
                lexists(&at) && is_dir(&at)
            })
            .cloned()
            .collect();
        bases.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        bases.dedup();
        out.insert(seg.to_string(), bases);
    }
    out
}

/// The budgets the ratchets hold the tree to.
#[derive(Clone, Debug)]
pub struct Budgets {
    pub line: usize,
    pub bare: usize,
    pub rootless_line: usize,
    pub rootless_bare: usize,
    pub rootless_stale_line: usize,
    /// `ROOTLESS_RESIDUE_BY_SEGMENT`: one row per undeclared candidate segment.
    pub residue: BTreeMap<String, usize>,
    pub rootless_total: usize,
    pub pico_line: usize,
    pub pico_bare: usize,
    pub basename_line: usize,
}

/// `ROOTLESS_RESIDUE_BY_SEGMENT`: the undeclared root-less occurrences each candidate segment may
/// hold.
const RESIDUE_ROWS: [(&str, usize); 28] = [
    ("auth", 5),
    ("codec", 3),
    ("dispatcher", 46),
    ("establishment", 33),
    ("ext", 13),
    ("lowlatency", 3),
    ("memory_backend", 11),
    ("protocol", 7),
    ("replication", 2),
    ("routing", 1),
    ("runtime", 1),
    ("storages_mgt", 23),
    ("unicast", 74),
    ("universal", 6),
    ("zenoh-backend-traits", 8),
    ("zenoh-codec", 40),
    ("zenoh-config", 12),
    ("zenoh-link", 1),
    ("zenoh-link-commons", 4),
    ("zenoh-link-tcp", 2),
    ("zenoh-link-tls", 5),
    ("zenoh-link-udp", 7),
    ("zenoh-link-ws", 2),
    ("zenoh-plugin-rest", 2),
    ("zenoh-plugin-storage-manager", 4),
    ("zenoh-protocol", 36),
    ("zenoh-runtime", 2),
    ("zenoh-util", 3),
];

impl Budgets {
    /// The tree's budgets (`LINE_BUDGET` and the rest), measured, and held nowhere else: a count
    /// that moves is a commit that moves its budget here.
    pub fn tree() -> Budgets {
        Budgets {
            line: 280,
            bare: 51,
            rootless_line: 74,
            rootless_bare: 25,
            rootless_stale_line: 0,
            residue: RESIDUE_ROWS
                .iter()
                .map(|(seg, n)| (seg.to_string(), *n))
                .collect(),
            rootless_total: 455,
            pico_line: 304,
            pico_bare: 125,
            basename_line: 1125,
        }
    }

    /// `rootless_undeclared_budget`: the residue budget as one figure.
    pub fn undeclared(&self) -> usize {
        self.residue.values().sum()
    }
}

/// The tree a run reads: the tracked files, their cited texts and what else `run` asks of it.
pub struct Tree {
    /// `tracked_files`: `git ls-files` split on whitespace, the skipped subtrees left out.
    pub files: Vec<String>,
    /// The texts of those files that hold a literal some form needs, in their order.
    pub cited: Vec<Cited>,
    /// `tracked_names`: the file name of every tracked path, the skipped subtrees included.
    pub names: HashSet<String>,
    pub pico: PicoCheckout,
    /// `scripts/run-ci.sh`, when the tree has it.
    pub runci: Option<String>,
}

/// `git ls-files` of the tree at `root`, split on whitespace as the script splits it.
fn listing(root: &Path) -> Result<Vec<String>, String> {
    let listing = git::git(root, &["ls-files"]).map_err(|e| e.to_string())?;
    Ok(py::split_ws(&py::decode_replace(&listing))
        .into_iter()
        .map(String::from)
        .collect())
}

/// The paths of a listing outside the skipped subtrees.
fn unskipped(listed: Vec<String>) -> Vec<String> {
    listed
        .into_iter()
        .filter(|f| !SKIP_PREFIXES.iter().any(|skip| f.starts_with(skip)))
        .collect()
}

/// `tracked_files`: the tracked paths of the tree at `root`, the skipped subtrees left out.
pub fn tracked_files(root: &Path) -> Result<Vec<String>, String> {
    Ok(unskipped(listing(root)?))
}

impl Tree {
    /// The work tree of `cx`, each file read once through its corpus.
    pub fn of_work_tree(cx: &Context) -> Result<Tree, String> {
        let root = cx.root();
        let listed = listing(root)?;
        let names = listed
            .iter()
            .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
            .collect();
        let files = unskipped(listed);
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        let present: Vec<&SourceFile> = files.iter().filter_map(|f| corpus.file(f)).collect();
        let cited = corpus
            .par_map(&present, |file| {
                file.bytes()
                    .ok()
                    .and_then(|bytes| Cited::of_bytes(file.path(), bytes))
            })
            .into_iter()
            .flatten()
            .collect();
        let runci = corpus
            .text("scripts/run-ci.sh")
            .ok()
            .flatten()
            .map(py::universal_newlines);
        Ok(Tree {
            files,
            cited,
            names,
            pico: pico_checkout(root),
            runci,
        })
    }

    /// A tree of the files handed in, tracked in path order, with `runci` beside them untracked
    /// and no submodule.
    pub fn in_memory(files: &[(&str, &str)], runci: Option<&str>) -> Tree {
        let mut files: Vec<(&str, &str)> = files.to_vec();
        files.sort_by_key(|(rel, _)| *rel);
        Tree {
            files: files.iter().map(|(rel, _)| rel.to_string()).collect(),
            cited: files
                .iter()
                .map(|(rel, text)| Cited::new(rel, text))
                .collect(),
            names: files
                .iter()
                .map(|(rel, _)| rel.rsplit('/').next().unwrap_or(rel).to_string())
                .collect(),
            pico: PicoCheckout::unrecorded(),
            runci: runci.map(str::to_string),
        }
    }
}

/// The call of the resolution arm in `scripts/run-ci.sh`, through the entry point every wired gate
/// runs by.
static RESOLVE_WIRED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"scripts/wz-verify\.sh\s+upstream_citation_anchor_gate\s+--check\s+--resolve",
        pyre::NONE,
    )
});

/// `resolution_arm_is_wired`: whether a live (non-comment) line of `scripts/run-ci.sh` runs the
/// resolution arm; an absent `run-ci.sh` answers no.
pub fn resolution_arm_is_wired(runci: Option<&str>) -> bool {
    runci.is_some_and(|text| {
        py::splitlines(text)
            .into_iter()
            .filter(|line| !py::lstrip(line).starts_with('#'))
            .any(|line| RESOLVE_WIRED.is_match(line))
    })
}

fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
}

/// `os.path.expanduser` of `~` and `~/...` from `HOME`.
fn expanduser(path: &str) -> String {
    let Some(rest) = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    else {
        return path.to_string();
    };
    match env("HOME") {
        Some(home) => {
            let joined = format!("{}{rest}", home.trim_end_matches('/'));
            if joined.is_empty() {
                "/".to_string()
            } else {
                joined
            }
        }
        None => path.to_string(),
    }
}

/// `a / b` of a path and a relative path, as pathlib writes it.
fn join_path(a: &str, b: &str) -> String {
    if a.ends_with('/') {
        pathlib_str(&format!("{a}{b}"))
    } else {
        pathlib_str(&format!("{a}/{b}"))
    }
}

/// `Path(os.environ.get("HOME", "~"))`, before `expanduser`.
fn home_raw() -> String {
    pathlib_str(&env("HOME").unwrap_or_else(|| "~".to_string()))
}

/// The directories under `dir` that `glob` lists for a wildcard: not hidden, a directory
/// (following a link), named as `keep` accepts; in the directory's order.
fn glob_dirs(dir: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| is_dir(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.') && keep(name))
        .collect()
}

/// The places the pinned zenoh manifest is looked for (`upstream_feature_census.upstream_anchors`,
/// its manifests), in order; an error is the `ValueError` of a relative `WZ_ARTIFACT_ROOT`.
fn manifest_candidates(checkout: &Path, version: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if let Some(explicit) = env("ZENOHD_SRC").filter(|v| !v.is_empty()) {
        out.push(join_path(&pathlib_str(&explicit), "zenoh/Cargo.toml"));
    }
    let artifact_root = match env("WZ_ARTIFACT_ROOT").filter(|v| !v.is_empty()) {
        None => checkout.to_string_lossy().into_owned(),
        Some(value) if value.starts_with('/') => py::normpath(&value),
        Some(value) => {
            return Err(format!(
                "ValueError: WZ_ARTIFACT_ROOT must be an absolute path, got {}",
                py::py_repr_str(&value)
            ))
        }
    };
    out.push(join_path(
        &artifact_root,
        "target/zenohd-build/zenoh-src/zenoh/Cargo.toml",
    ));
    let store = match env("WZ_ORACLE_STORE").filter(|v| !v.is_empty()) {
        Some(store) => pathlib_str(&store),
        None => {
            let cache = env("XDG_CACHE_HOME")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| join_path(&home_raw(), ".cache"));
            join_path(
                &pathlib_str(&expanduser(&pathlib_str(&cache))),
                "watching-zenoh/oracles",
            )
        }
    };
    out.push(join_path(
        &store,
        &format!("zenohd/{version}/src/zenoh/Cargo.toml"),
    ));
    let home = pathlib_str(&expanduser(&home_raw()));
    let checkouts = join_path(&home, ".cargo/git/checkouts");
    let mut found = Vec::new();
    for repo in glob_dirs(&checkouts, |name| name.starts_with("zenoh-")) {
        let repo = join_path(&checkouts, &repo);
        for rev in glob_dirs(&repo, |_| true) {
            let crate_dir = join_path(&repo, &format!("{rev}/zenoh"));
            if is_dir(Path::new(&crate_dir)) && lexists(&Path::new(&crate_dir).join("Cargo.toml")) {
                found.push(format!("{crate_dir}/Cargo.toml"));
            }
        }
    }
    found.sort();
    out.extend(found);
    let cargo_home = match env("CARGO_HOME") {
        Some(cargo_home) => pathlib_str(&cargo_home),
        None => join_path(&home, ".cargo"),
    };
    let registry = join_path(&cargo_home, "registry/src");
    let mut found = Vec::new();
    for index in glob_dirs(&registry, |_| true) {
        let crate_dir = join_path(&registry, &format!("{index}/zenoh-{version}"));
        if is_dir(Path::new(&crate_dir)) && lexists(&Path::new(&crate_dir).join("Cargo.toml")) {
            found.push(format!("{crate_dir}/Cargo.toml"));
        }
    }
    found.sort();
    out.extend(found);
    Ok(out)
}

/// `checkout_at_pin`: whether the checkout at `root` declares version `want` (the `zenoh`
/// crate's manifest, else the workspace's).
pub fn checkout_at_pin(root: &str, want: &str) -> bool {
    static VERSION: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"^version\s*=\s*"([^"]+)""#, pyre::M));
    let root = Path::new(root);
    for manifest in [
        root.join("zenoh").join("Cargo.toml"),
        root.join("Cargo.toml"),
    ] {
        if !is_file(&manifest) {
            continue;
        }
        let text = read_text(&manifest).unwrap_or_default();
        if VERSION.search(&text).is_some_and(|m| m.g(1) == want) {
            return true;
        }
    }
    false
}

/// `upstream_root`: the first candidate checkout that holds the protocol crate and declares the
/// pinned version; none when none does.
pub fn upstream_root(checkout: &Path, version: &str) -> Result<Option<Pin>, String> {
    for manifest in manifest_candidates(checkout, version)? {
        if !is_file(Path::new(&manifest)) {
            continue;
        }
        let root = pathlib_parent(&pathlib_parent(&manifest));
        let protocol = Path::new(&root)
            .join("commons")
            .join("zenoh-protocol")
            .join("src")
            .join("lib.rs");
        if !is_file(&protocol) {
            continue;
        }
        if checkout_at_pin(&root, version) {
            return Ok(Some(Pin::at(&root)));
        }
    }
    Ok(None)
}

/// `upstream_feature_census.UPSTREAM_VERSION`, read from the tree.
pub fn upstream_version(cx: &Context) -> Option<String> {
    static LINE: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"^UPSTREAM_VERSION\s*=\s*"([^"]*)""#, pyre::M));
    let corpus = cx.corpus().ok()?;
    let text = corpus
        .text("scripts/lib/upstream_feature_census.py")
        .ok()??;
    LINE.search(text).map(|m| m.g(1).to_string())
}

/// The pinned checkout of the tree at `cx`, or none.
pub fn pinned(cx: &Context) -> Result<Option<Pin>, String> {
    let checkout = std::fs::canonicalize(cx.root()).unwrap_or_else(|_| cx.root().to_path_buf());
    match upstream_version(cx) {
        Some(version) => upstream_root(&checkout, &version),
        None => Ok(None),
    }
}

/// What a resolving run without a checkout prints.
const NO_CHECKOUT: &str = "  upstream-citation-anchor: FAIL -- no pinned zenoh checkout is \
    reachable, so no citation could be resolved. That is a skip, and a skip must not report \
    green (open debt 581 condition 3). Point ZENOHD_SRC at a checkout of the pinned tag.";

/// `FORM_ONLY_NOTICE`.
pub const FORM_ONLY_NOTICE: &str = "  upstream-citation-anchor: the RESOLUTION arm did NOT run \
    -- no checkout declaring the pinned version is reachable on this machine. The FORM arm below \
    graded shape only; a citation naming a path or needle that no longer exists upstream will \
    reach origin and be caught by hosted Layer Z.";

/// `resolve_mode`: `(resolve, notice)` for one invocation; `--resolve` wins.
pub fn resolve_mode(
    explicit: bool,
    opportunistic: bool,
    pinned: bool,
) -> (bool, Option<&'static str>) {
    if explicit {
        return (true, None);
    }
    if !opportunistic {
        return (false, None);
    }
    if pinned {
        return (true, None);
    }
    (false, Some(FORM_ONLY_NOTICE))
}

/// `run`: the form arm, and with `resolve` the resolution arm against `pin`.
pub fn run(tree: &Tree, pin: Option<&Pin>, resolve: bool, budgets: &Budgets) -> Report {
    let mut report = Report::default();
    if resolve && pin.is_none() {
        report.err(NO_CHECKOUT);
        report.code = 1;
        return report;
    }
    let pin = if resolve { pin } else { None };
    let rootless_loc = pin.map(rootless_locations);
    let (counts, findings) = scan(&tree.cited, pin, rootless_loc.as_ref());
    let total = counts.anchored
        + counts.line
        + counts.bare
        + counts.rootless_line
        + counts.rootless_bare
        + counts.gone
        + counts.absent;
    let teachers = rootless_candidate_teachers(&tree.cited, &own_directory_names(&tree.files));
    let undeclared_candidates: Vec<&String> = teachers
        .keys()
        .filter(|seg| !ROOTLESS_SEGMENTS.contains(&seg.as_str()))
        .collect();
    let by_file = segment_occurrences_by_file(&tree.cited);
    let residue: BTreeMap<String, usize> = undeclared_candidates
        .iter()
        .filter_map(|seg| {
            by_file
                .get(*seg)
                .map(|per| ((*seg).clone(), per.values().sum()))
        })
        .collect();
    let undeclared: usize = residue.values().sum();
    let undeclared_budget = budgets.undeclared();

    let where_ = match pin {
        Some(pin) => format!("pin at {}", pin.shown()),
        None => "FORM arm only".to_string(),
    };
    report.out(format!(
        "  upstream-citation-anchor: {total} upstream citation(s) across {} tracked file(s) -- \
         {} anchored, {} line-form (budget {}), {} bare (budget {}), {}/{} root-less line/bare \
         (budgets {}/{}) over {} declared segment(s), {} marked @ REMOVED, {} marked @ ABSENT; \
         {where_}",
        tree.files.len(),
        counts.anchored,
        counts.line,
        budgets.line,
        counts.bare,
        budgets.bare,
        counts.rootless_line,
        counts.rootless_bare,
        budgets.rootless_line,
        budgets.rootless_bare,
        ROOTLESS_SEGMENTS.len(),
        counts.gone,
        counts.absent,
    ));
    report.out(format!(
        "  upstream-citation-anchor: root-less residue -- {undeclared} occurrence(s) under {} \
         derived candidate segment(s) this axis does not yet grade (budget {undeclared_budget} \
         over {} per-segment row(s)); open debt 647. {} root-less occurrence(s) in all (budget \
         {}) -- declaring a segment moves an occurrence between these, it never changes the \
         total",
        undeclared_candidates.len(),
        budgets.residue.len(),
        counts.rootless_line + counts.rootless_bare + undeclared,
        budgets.rootless_total,
    ));
    if resolve {
        report.out(format!(
            "  upstream-citation-anchor: root-less stale lines -- {} citation(s) name a line past \
             the end of a file that still exists (budget {}). The PATH of every root-less \
             citation resolved; these line NUMBERS did not.",
            counts.rootless_stale_line, budgets.rootless_stale_line
        ));
    } else {
        report.out(
            "  upstream-citation-anchor: the RESOLUTION arm (does each path and needle still \
             exist upstream?) is DEFERRED to Layer Z, which has a pinned source tree. This run \
             graded the FORM only -- do not read it as 'every citation resolves'.",
        );
    }

    if total == 0 {
        report.err(
            "  upstream-citation-anchor: FAIL -- ZERO upstream citations found. A scanner that \
             located no subjects has agreed with nothing; either the pattern stopped matching or \
             the population moved.",
        );
        report.code = 1;
        return report;
    }
    let mut failed = false;
    if counts.anchored == 0 {
        report.err(
            "  upstream-citation-anchor: FAIL -- no citation uses the anchored form, so the half \
             of this gate that RESOLVES a needle has a population of zero and could never fail.",
        );
        failed = true;
    }
    for f in &findings {
        report.err(format!(
            "  upstream-citation-anchor: {}: {}",
            f.where_, f.detail
        ));
    }
    if !findings.is_empty() {
        report.err(format!(
            "  upstream-citation-anchor: FAIL -- {} citation(s) do not resolve against the pinned \
             checkout. Repair the CITATION (move it to the `path` @ `needle` form, or correct \
             the path); do not widen this gate.",
            findings.len()
        ));
        failed = true;
    }
    if let Some(pin) = pin {
        let missing = upstream_roots_missing(&tree.cited, pin);
        if !missing.is_empty() {
            let names: Vec<&String> = missing.iter().collect();
            report.err(format!(
                "  upstream-citation-anchor: FAIL -- this tree cites {}, which {} a TOP-LEVEL \
                 directory of the pin that `UPSTREAM_ROOTS` does not list. Such a citation is \
                 root-anchored and yet lands in no bucket at all -- not anchored, not line, not \
                 bare, and not a root-less candidate either, since the candidate rule derives \
                 from paths this pattern already matches. Add the root, and move its citations to \
                 the `path` @ `needle` form in the same commit so the LINE and BARE ratchets do \
                 not have to move (open debt 653).",
                crate::text::py_str_list(&names),
                if missing.len() == 1 { "is" } else { "are" }
            ));
            failed = true;
        }
    }
    if counts.gone == 0 {
        report.err(
            "  upstream-citation-anchor: FAIL -- no citation uses the `path` @ REMOVED form, so \
             the arm that checks an ASSERTED ABSENCE has a population of zero and could never \
             fail. That arm reds when upstream brings a path BACK; with no subjects it grades \
             nothing (open debt 581 condition 3, and 651's own reason for existing).",
        );
        failed = true;
    }
    if teachers.is_empty() {
        report.err(
            "  upstream-citation-anchor: FAIL -- the root-less candidate derivation found NO \
             segment. It reads the directory components of this tree's own root-anchored \
             citations, so an empty answer means those stopped matching, not that the residue \
             is clean.",
        );
        failed = true;
    }
    for (name, got, budget) in [
        ("line", counts.line, budgets.line),
        ("bare", counts.bare, budgets.bare),
        ("rootless_line", counts.rootless_line, budgets.rootless_line),
        ("rootless_bare", counts.rootless_bare, budgets.rootless_bare),
    ] {
        if got > budget {
            report.err(format!(
                "  upstream-citation-anchor: FAIL -- {got} {name}-form citation(s), budget \
                 {budget}. This commit ADDED one. Write it as `path` @ `needle` instead; never \
                 raise the budget."
            ));
            failed = true;
        } else if got < budget {
            report.err(format!(
                "  upstream-citation-anchor: FAIL -- {got} {name}-form citation(s), budget \
                 {budget}. This commit REMOVED one, which is the direction we want: lower {}_BUDGET \
                 to {got} in this same commit so the ratchet holds.",
                name.to_uppercase()
            ));
            failed = true;
        }
    }
    if resolve && counts.rootless_stale_line != budgets.rootless_stale_line {
        let got = counts.rootless_stale_line;
        let moved = if got > budgets.rootless_stale_line {
            "ADDED"
        } else {
            "REMOVED"
        };
        report.err(format!(
            "  upstream-citation-anchor: FAIL -- {got} root-less line-form citation(s) name a line \
             past the end of a file that DOES exist at the pin, budget {}. This commit {moved} \
             one. Up means a new stale line was written: cite it as `path` @ `needle` with its \
             root instead. Down means one was repaired: lower ROOTLESS_STALE_LINE_BUDGET to {got} \
             in this same commit so the ratchet holds.",
            budgets.rootless_stale_line
        ));
        failed = true;
    }
    let rows = residue_ratchet_report(
        &budgets.residue,
        &residue,
        &teachers,
        &by_file,
        &ROOTLESS_SEGMENTS,
        "ROOTLESS_RESIDUE_BY_SEGMENT",
    );
    if !rows.is_empty() {
        report.err(format!(
            "  upstream-citation-anchor: FAIL -- the root-less residue is {undeclared} against a \
             budget of {undeclared_budget}, and {} segment(s) moved:",
            rows.len()
        ));
        for row in &rows {
            report.err(format!("      - {row}"));
        }
        failed = true;
    }
    let rootless_total = counts.rootless_line + counts.rootless_bare + undeclared;
    if rootless_total > budgets.rootless_total {
        report.err(format!(
            "  upstream-citation-anchor: FAIL -- {rootless_total} root-less occurrence(s) in all, \
             budget {}. Declaring a segment CANNOT move this number -- an occurrence only leaves \
             the residue for a bucket -- so a rise is a root-less token that was either WRITTEN \
             or EXPOSED: a rooted citation of a directory nothing had cited with its root makes \
             that directory a candidate and brings every token already under it into the count, \
             in files this commit may never have touched. The per-segment lines above say which. \
             Give each token its root, in the `path` @ `needle` form; never raise this budget.",
            budgets.rootless_total
        ));
        failed = true;
    } else if rootless_total < budgets.rootless_total {
        report.err(format!(
            "  upstream-citation-anchor: FAIL -- {rootless_total} root-less occurrence(s) in all, \
             budget {}. This commit REMOVED one, which is the direction we want: a citation was \
             given its root or marked @ REMOVED. Lower ROOTLESS_TOTAL_BUDGET to {rootless_total} \
             in this same commit so the ratchet holds.",
            budgets.rootless_total
        ));
        failed = true;
    }

    let (pico_counts, pico_findings) = scan_pico(&tree.cited, tree.pico.dir.as_deref());
    let basenames = scan_basenames(&tree.cited, &tree.names);
    let resolved = match &tree.pico.dir {
        Some(_) => "resolved against the submodule at its recorded commit".to_string(),
        None => format!("FORM only: {}", tree.pico.why),
    };
    report.out(format!(
        "  upstream-citation-anchor: pico axis -- {} citation(s) of {PICO_ROOT}: {} anchored, {} \
         line-form (budget {}), {} bare (budget {}); {resolved}. Basename axis -- {basenames} line \
         citation(s) of a file name this checkout does not track (budget {}).",
        pico_counts.total(),
        pico_counts.anchored,
        pico_counts.line,
        budgets.pico_line,
        pico_counts.bare,
        budgets.pico_bare,
        budgets.basename_line,
    ));
    let (pico_rc, refusals) = pico_verdict(
        &pico_counts,
        &pico_findings,
        basenames,
        tree.pico.recorded,
        budgets,
    );
    for line in &refusals {
        report.err(format!("  upstream-citation-anchor: FAIL -- {line}"));
    }
    failed |= pico_rc != 0;
    if !resolve && !resolution_arm_is_wired(tree.runci.as_deref()) {
        report.err(
            "  upstream-citation-anchor: FAIL -- this run DEFERRED resolution to Layer Z, and no \
             live (non-comment) line of scripts/run-ci.sh invokes this gate with `--check \
             --resolve`. A half deferred to nothing is a skip reporting green, which is the rule \
             this gate enforces one level down (open debt 581 condition 3). Restore the Layer Z \
             invocation; do not relax this check.",
        );
        failed = true;
    }
    if failed {
        report.code = 1;
    } else if resolve {
        report.out(
            "  upstream-citation-anchor: OK -- every anchored citation resolves against the pinned \
             checkout, every root-less path resolves under EXACTLY ONE of the directories the pin \
             gives its segment, every path marked @ REMOVED is still ABSENT there, and all four \
             legacy forms plus the three root-less ratchets sit exactly on their budget; the pico \
             and basename ratchets too.",
        );
    } else {
        report.out(
            "  upstream-citation-anchor: OK (FORM) -- every zenoh-Rust occurrence and every rooted \
             pico occurrence is classified, and all four legacy forms and the pico and basename \
             ratchets sit exactly on their budget. Nothing here was resolved against the zenoh \
             pin, so neither the root-less paths nor the stale-line ratchet was graded. A pico \
             path written without its in-tree root, and a basename this checkout also tracks, \
             are in no bucket.",
        );
    }
    report
}

/// `check_prose`: a round's own prose, graded before it is appended to the ledger.
pub fn check_prose(cx: &Context, paths: &[String]) -> Report {
    let mut report = Report::default();
    if paths.is_empty() {
        report.err("ledger-citation: FAIL -- no prose file given");
        report.err("  A gate that scanned nothing must not report green.");
        report.code = 1;
        return report;
    }
    let mut rels = Vec::new();
    let mut missing = Vec::new();
    for given in paths {
        match std::fs::canonicalize(given) {
            Ok(resolved) if resolved.is_file() => rels.push(
                resolved
                    .to_string_lossy()
                    .trim_start_matches('/')
                    .to_string(),
            ),
            _ => missing.push(given),
        }
    }
    if !missing.is_empty() {
        for name in missing {
            report.err(format!("ledger-citation: FAIL -- {name} is not readable"));
        }
        report.code = 1;
        return report;
    }
    let pin = match pinned(cx) {
        Ok(Some(pin)) => pin,
        Ok(None) => {
            report.err(
                "ledger-citation: SKIP -- no pinned checkout on this machine, so the form arm \
                 alone would pass a citation naming nothing",
            );
            return report;
        }
        Err(message) => return Report::refused(message),
    };
    let cited: Vec<Cited> = rels
        .iter()
        .filter_map(|rel| {
            let bytes = std::fs::read(Path::new("/").join(rel)).ok()?;
            Cited::of_bytes(rel, &bytes)
        })
        .collect();
    let loc = rootless_locations(&pin);
    let (counts, findings) = scan(&cited, Some(&pin), Some(&loc));
    let unanchored = counts.bare + counts.line + counts.rootless_bare + counts.rootless_line;
    report.out(format!(
        "ledger-citation: {} prose file(s), {} anchored, {} bare, {} line-form, {}/{} root-less \
         bare/line, {} @ REMOVED, {} @ ABSENT",
        rels.len(),
        counts.anchored,
        counts.bare,
        counts.line,
        counts.rootless_bare,
        counts.rootless_line,
        counts.gone,
        counts.absent
    ));
    if unanchored > 0 {
        report.err(format!(
            "ledger-citation: FAIL -- {unanchored} upstream citation(s) in this round's prose are \
             not anchored, and a changelog entry FREEZES on append."
        ));
        report.err(
            "  Write it as `path` @ `needle`, BOTH halves backticked and on ONE line. The \
             anchor's leader set is // /// //! # #! * and a markdown '- ' bullet is not in it, so \
             a citation wrapped across two bullets is silently demoted to bare.",
        );
        report.code = 1;
    }
    for finding in &findings {
        report.err(format!("ledger-citation: FAIL -- {}", finding.repr()));
        report.code = 1;
    }
    report
}

/// The options the script's argparse knows, in the order it adds them.
const OPTIONS: [&str; 7] = [
    "-h",
    "--help",
    "--check",
    "--selftest",
    "--resolve",
    "--resolve-if-pinned",
    "--prose",
];

/// The usage line argparse prints, wrapped at 80 columns.
fn usage() -> String {
    let indent = " ".repeat(40);
    format!(
        "usage: {PROG} [-h] [--check] [--selftest]\n{indent}[--resolve] [--resolve-if-pinned]\n\
         {indent}[--prose [FILE ...]]"
    )
}

/// What `--help` prints.
fn help() -> String {
    let pad = " ".repeat(23);
    format!(
        "{}\n\nUpstream claims must resolve against the pinned checkout.\n\noptions:\n  \
         -h, --help           show this help message and exit\n  \
         --check              read the real tree\n  \
         --selftest           drive the verdicts\n  \
         --resolve            also resolve every path and needle against the pinned\n\
         {pad}checkout (requires one; without this flag only the FORM\n\
         {pad}arm runs)\n  \
         --resolve-if-pinned  resolve when a correctly-pinned checkout is reachable,\n\
         {pad}and ANNOUNCE a form-only run when none is (for a git\n\
         {pad}hook, where the checkout is a fact about the machine\n\
         {pad}and not about the push)\n  \
         --prose [FILE ...]   grade a ROUND'S OWN prose files before they are\n\
         {pad}appended to the changelog, refusing any upstream\n\
         {pad}citation that is not anchored (see `check_prose`)\n",
        usage()
    )
}

/// The script's arguments.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    selftest: bool,
    resolve: bool,
    resolve_if_pinned: bool,
    prose: Option<Vec<String>>,
}

/// What parsing the argv came to.
#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Args(Args),
    Help,
    /// `ap.error`'s message.
    Error(String),
}

/// One argument as argparse classifies it: an option (`None` for one it does not know) with
/// the option string it matched and an attached value, or not an option.
enum Class {
    Positional,
    Option(Option<&'static str>, String, Option<String>),
}

/// `_parse_optional`.
fn classify(arg: &str) -> Result<Class, String> {
    if !arg.starts_with('-') {
        return Ok(Class::Positional);
    }
    if let Some(option) = OPTIONS.iter().copied().find(|o| *o == arg) {
        return Ok(Class::Option(Some(option), arg.to_string(), None));
    }
    if arg.chars().count() == 1 {
        return Ok(Class::Positional);
    }
    if let Some((flag, value)) = arg.split_once('=') {
        if let Some(option) = OPTIONS.iter().copied().find(|o| *o == flag) {
            return Ok(Class::Option(
                Some(option),
                flag.to_string(),
                Some(value.to_string()),
            ));
        }
    }
    let mut tuples: Vec<(&'static str, Option<String>)> = Vec::new();
    if arg.starts_with("--") {
        let (prefix, value) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some(value.to_string())),
            None => (arg, None),
        };
        for option in OPTIONS {
            if option.starts_with(prefix) {
                tuples.push((option, value.clone()));
            }
        }
    } else {
        let short: String = arg.chars().take(2).collect();
        let short_value: String = arg.chars().skip(2).collect();
        for option in OPTIONS {
            if option == short {
                tuples.push((option, Some(short_value.clone())));
            } else if option.starts_with(arg) {
                tuples.push((option, None));
            }
        }
    }
    match tuples.len() {
        0 => {}
        1 => {
            let (option, value) = tuples.remove(0);
            return Ok(Class::Option(Some(option), option.to_string(), value));
        }
        _ => {
            let names: Vec<&str> = tuples.iter().map(|(option, _)| *option).collect();
            return Err(format!(
                "ambiguous option: {arg} could match {}",
                names.join(", ")
            ));
        }
    }
    static NEGATIVE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^-\d+$|^-\d*\.\d+$", pyre::NONE));
    if NEGATIVE.is_match(arg) || arg.contains(' ') {
        return Ok(Class::Positional);
    }
    Ok(Class::Option(None, arg.to_string(), None))
}

/// The name argparse gives an option's action in an error.
fn action_name(option: &str) -> &'static str {
    match option {
        "-h" | "--help" => "-h/--help",
        "--check" => "--check",
        "--selftest" => "--selftest",
        "--resolve" => "--resolve",
        "--resolve-if-pinned" => "--resolve-if-pinned",
        _ => "--prose",
    }
}

/// The script's `ap.parse_args()` over `argv` (Python 3.12's argparse).
fn parse(argv: &[String]) -> Parsed {
    let mut classes: Vec<Option<Class>> = Vec::new();
    let mut rest = argv.iter();
    for arg in rest.by_ref() {
        if arg == "--" {
            classes.push(None);
            break;
        }
        match classify(arg) {
            Ok(class) => classes.push(Some(class)),
            Err(message) => return Parsed::Error(message),
        }
    }
    classes.extend(rest.map(|_| Some(Class::Positional)));
    let is_option = |i: usize| matches!(classes[i], Some(Class::Option(..)));
    let positional = |i: usize| matches!(classes[i], Some(Class::Positional));
    let mut args = Args::default();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while let Some(next) = (i..argv.len()).find(|&j| is_option(j)) {
        extras.extend(argv[i..next].iter().map(String::as_str));
        i = next + 1;
        let Some(Class::Option(found, option, value)) = &classes[next] else {
            unreachable!("found as an option");
        };
        let Some(mut action) = *found else {
            extras.push(&argv[next]);
            continue;
        };
        let mut option = option.clone();
        let mut value = value.clone();
        // The actions one argument takes, in order: a single-dash flag with letters after it
        // is each of them in turn.
        let mut taken: Vec<&'static str> = Vec::new();
        loop {
            let Some(attached) = value.take() else {
                if action == "--prose" {
                    let end = (i..argv.len())
                        .find(|&j| !positional(j))
                        .unwrap_or(argv.len());
                    args.prose = Some(argv[i..end].to_vec());
                    i = end;
                }
                taken.push(action);
                break;
            };
            if action == "--prose" {
                args.prose = Some(vec![attached]);
                taken.push(action);
                break;
            }
            let short = option.chars().nth(1) != Some('-');
            if short && !attached.is_empty() {
                let mut chars = attached.chars();
                let combined = format!("-{}", chars.next().unwrap_or('-'));
                if let Some(found) = OPTIONS.iter().copied().find(|o| *o == combined) {
                    taken.push(action);
                    action = found;
                    option = combined;
                    let rest: String = chars.collect();
                    value = (!rest.is_empty()).then_some(rest);
                    continue;
                }
            }
            return Parsed::Error(format!(
                "argument {}: ignored explicit argument {}",
                action_name(action),
                py::py_repr_str(&attached)
            ));
        }
        for action in taken {
            if action == "-h" || action == "--help" {
                return Parsed::Help;
            }
            apply(&mut args, action);
        }
    }
    extras.extend(argv[i.min(argv.len())..].iter().map(String::as_str));
    if !extras.is_empty() {
        return Parsed::Error(format!("unrecognized arguments: {}", extras.join(" ")));
    }
    Parsed::Args(args)
}

/// A flag's `store_true`.
fn apply(args: &mut Args, action: &str) {
    match action {
        "--selftest" => args.selftest = true,
        "--resolve" => args.resolve = true,
        "--resolve-if-pinned" => args.resolve_if_pinned = true,
        _ => {}
    }
}

/// What the script's `main` does with `argv`.
fn main_report(cx: &Context, argv: &[String]) -> Report {
    let args = match parse(argv) {
        Parsed::Help => {
            return Report {
                stdout: help(),
                ..Report::default()
            }
        }
        Parsed::Error(message) => return Report::usage_error(&usage(), PROG, &message),
        Parsed::Args(args) => args,
    };
    if args.selftest {
        return selftest(cx);
    }
    if let Some(paths) = &args.prose {
        return check_prose(cx, paths);
    }
    let pin = match pinned(cx) {
        Ok(pin) => pin,
        Err(message) => return Report::refused(message),
    };
    let (resolve, notice) = resolve_mode(args.resolve, args.resolve_if_pinned, pin.is_some());
    let mut report = Report::default();
    if let Some(notice) = notice {
        report.err(notice);
    }
    let body = if resolve && pin.is_none() {
        run(&Tree::in_memory(&[], None), None, true, &Budgets::tree())
    } else {
        match Tree::of_work_tree(cx) {
            Ok(tree) => run(&tree, pin.as_ref(), resolve, &Budgets::tree()),
            Err(message) => Report::refused(message),
        }
    };
    append(&mut report, &body);
    report.code = body.code;
    report
}

/// `report` followed by what `more` printed.
fn append(report: &mut Report, more: &Report) {
    report.stdout.push_str(&more.stdout);
    report.stderr.push_str(&more.stderr);
}

/// The gate, as the registry finds it.
pub struct UpstreamCitationAnchor;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UpstreamCitationAnchor;

impl Gate for UpstreamCitationAnchor {
    fn python(&self) -> &'static str {
        "scripts/lib/upstream_citation_anchor_gate.py"
    }

    fn wired(&self) -> bool {
        true
    }

    fn check(&self, cx: &Context) -> Report {
        main_report(cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        main_report(cx, argv)
    }
}

/// `selftest`: every case over its fixtures, this file's own text judged against the candidate
/// segments of the tree at `cx`.
pub fn selftest(cx: &Context) -> Report {
    let own_candidates = Tree::of_work_tree(cx)
        .map(|tree| rootless_candidates(&tree.cited, &own_directory_names(&tree.files)));
    match own_candidates {
        Ok(own_candidates) => selftest_with(&own_candidates),
        Err(message) => Report::refused(format!(
            "  upstream-citation-anchor: SELFTEST FAIL -- the tree cannot be read: {message}"
        )),
    }
}

/// The selftest, with the tree's candidate segments given.
fn selftest_with(own_candidates: &BTreeSet<String>) -> Report {
    let fx = match Fx::new() {
        Ok(fx) => fx,
        Err(message) => {
            return Report::refused(format!(
                "  upstream-citation-anchor: SELFTEST FAIL -- the fixtures cannot be written: \
                 {message}"
            ))
        }
    };
    let mut sel = Sel::new(&fx, own_candidates);
    for (_, case) in CASES {
        case(&mut sel);
    }
    let mut report = sel.report;
    for failure in &sel.failures {
        report.err(format!(
            "  upstream-citation-anchor: SELFTEST FAIL -- {failure}"
        ));
    }
    if sel.failures.is_empty() {
        report.out(PASSED);
    } else {
        report.code = 1;
    }
    report
}

/// What a passing selftest prints (the script's words; its rows are this file's cases).
const PASSED: &str =
    "  upstream-citation-anchor: selftest passed -- the rooted scan cases (mid-path match, \
    line past EOF, gone path in both forms, a resolving anchor not double-counted, a dead \
    needle, a gone anchored file, an empty population, and this file writing no upstream \
    path literal of its own), NINE on the root-less axis (a root-anchored LINE, BARE and \
    ANCHORED citation each NOT double-counted on it; a root-less line and a root-less bare \
    filed there and nowhere else; a gone root-less path as a finding; a stale root-less line \
    as a RATCHET and not a finding; the form arm counting without resolving; and a declared \
    segment the pin cannot uniquely place reding per occurrence), FIVE on the candidate \
    derivation (it proposes a segment a rooted citation names, excludes a directory of the \
    scanned tree, invents nothing from no citation, sizes the residue over UNDECLARED \
    segments only, and leaves a token no rooted citation proposes out of it), FIVE on the \
    absence marker (counted and not double-counted; the ROOTED form masked out of BARE, \
    which the live population cannot exercise; a marker on a path the pin STILL HAS reding, \
    which is the arm's other direction; the root-less form; and the form arm counting \
    without resolving), plus 22 run() verdicts -- zero population, no anchored citation, a \
    budget exceeded, a budget undershot, a mixed tree otherwise clean, a dead needle with \
    findings as the only live guard, no checkout while resolving, a clean tree returning 0, \
    EIGHT on the root-less budgets (all four on budget, the line budget exceeded and \
    undershot, the stale-line ratchet off by one, the residue ratchet on and off budget, and \
    the R2322 conservation total off in each direction while all four of the others sit \
    exactly on their number), the form arm passing with no checkout, and FOUR on the \
    deferral itself: the other arm wired (0), named only in a run-ci comment (1), no \
    run-ci.sh at all (1), and the resolution arm unaffected by any of it (0). \
    MUTATION-CHECKED, each guard against the rows that exist for it: disabling the budget \
    guard reds the budget row, disabling the findings guard reds the dead-needle row, and \
    making `resolution_arm_is_wired` always answer True reds the comment-only and absent \
    rows and nothing else. R2317 ran the same control over its six new guards and one came \
    back GREEN -- the lookbehind row, whose fixture used the ANCHORED form, which `scan` \
    masks before the root-less passes; re-cast on the LINE and BARE forms it reds. The other \
    five red as written: dropping the gone-path finding, the stale count, the refusal to \
    guess between two candidate directories, the residue count, and the component rule in \
    the candidate derivation. R2318 ran it again over the absence marker's five guards and \
    TWO came back green: nothing asserted that an UNMARKED tree reds, and every marked \
    fixture used a ROOTED path the residue never counted, so un-masking it changed nothing. \
    Both have rows now, and all five red. Item 897 added FIVE rows on the shape that reached \
    hosted C0 through a push the hook did not grade: README prose naming two root-less \
    source lines, one with a line RANGE, read by the form arm and by the resolution arm \
    (both red), the same text with the budgets on its count (green, so the red rows fail on \
    the budgets and on nothing else), and the paragraph repaired to the anchored form in \
    both arms (green). Mutation-checked: skipping markdown in the residue tally reds three \
    of them, and disabling the residue and conservation ratchets reds both red rows; and \
    `resolved_spans` grades an anchored and a declared root-less path and neither a residue \
    token nor a wz path. The pico and basename axes (items 697, 708, 724): a wrapped pico \
    anchor, a line and a template path counted once each; a DEAD needle and a line past the \
    end turning the verdict to 1 (the control); no checkout counting the same and resolving \
    nothing; a recorded submodule with no citation refused; the basename ratchet both ways; \
    and run() refusing a pico line over budget and passing it on budget";

/// `"/".join(parts)`: the fixtures' upstream paths are assembled, so this file, which both arms
/// scan, cites nothing.
fn p(parts: &[&str]) -> String {
    parts.join("/")
}

/// The segment-built paths the cases cite.
struct Names {
    unicast: String,
    gone: String,
    rooted_rl: String,
    rl: String,
    rl_gone: String,
    rooted_other: String,
    rl_other: String,
    rl_other_gone: String,
    mark: String,
}

/// The undeclared segment the residue cases use.
const OTHER: &str = "dispatcher";

impl Names {
    fn new() -> Names {
        let seg = ROOTLESS_SEGMENTS[0];
        let gone = p(&["io", "zenoh-transport", "src", "shm.rs"]);
        Names {
            unicast: p(&["io", "zenoh-link-commons", "src", "unicast.rs"]),
            mark: format!("// `{gone}` @ REMOVED\n"),
            gone,
            rooted_rl: p(&["zenoh", "src", "net", "routing", seg, "peer", "mod.rs"]),
            rl: p(&[seg, "peer", "mod.rs"]),
            rl_gone: p(&[seg, "vanished", "mod.rs"]),
            rooted_other: p(&["zenoh", "src", "net", "routing", OTHER, "tables.rs"]),
            rl_other: p(&[OTHER, "tables.rs"]),
            rl_other_gone: p(&[OTHER, "vanished.rs"]),
        }
    }
}

/// The pinned checkouts and the submodule checkout the cases resolve against, in a directory of
/// their own.
struct Fx {
    _dir: wz_corpus::scratch::TempDir,
    pin: Pin,
    pin2: Pin,
    pin3: Pin,
    pin4: Pin,
    pico: PathBuf,
    n: Names,
}

/// The needles of the README cases.
const NEEDLE_NET: &str = "let scout: ScoutingMessage = Scout {";
const NEEDLE_SRC: &str = "pub const VERSION: u8 = 0x09;";

impl Fx {
    fn new() -> Result<Fx, String> {
        let dir = wz_corpus::scratch::TempDir::new("wz-upstream-citation-anchor-")
            .map_err(|e| e.to_string())?;
        let base = dir.path.clone();
        let put = |rel: &str, text: &str| -> Result<(), String> {
            let path = base.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, text).map_err(|e| e.to_string())
        };
        let n = Names::new();
        let protocol = p(&["commons", "zenoh-protocol", "src", "lib.rs"]);
        put(&p(&["ref", &protocol]), "mod x;\n")?;
        put(&p(&["ref", &n.unicast]), "fn a() {}\nfn keeper() {}\n")?;
        put(
            &p(&["ref", &n.rooted_rl]),
            "fn hat_keeper() {}\nfn b() {}\n",
        )?;
        put(&p(&["ref", &n.rooted_other]), "fn other_keeper() {}\n")?;
        put(&p(&["ref", "ci", "x.rs"]), "fn ci_keeper() {}\n")?;
        for extra in ["a", "b"] {
            put(&p(&["ref2", extra, &n.rl]), "fn twin() {}\n")?;
        }
        std::fs::create_dir_all(base.join("ref3").join("unrelated")).map_err(|e| e.to_string())?;
        let rooted_net = p(&["zenoh", "src", "net", "runtime", "orchestrator.rs"]);
        put(
            &p(&["ref4", &rooted_net]),
            &format!("fn a() {{}}\n    {NEEDLE_NET}\n"),
        )?;
        put(&p(&["ref4", &protocol]), &format!("{NEEDLE_SRC}\n"))?;
        put(
            &p(&["pico", "src", "net", "filtering.c"]),
            "int a;\nint pico_keeper(void) { return 0; }\nint b;\n",
        )?;
        put(
            &p(&["pico", "include", "zenoh-pico", "config.h.in"]),
            "#define X 1\n",
        )?;
        put(
            &p(&["pico", "src", "net", "names.c"]),
            "const char *uri = \"a/b\";\n",
        )?;
        let pin = |name: &str| Pin::at(&base.join(name).to_string_lossy());
        Ok(Fx {
            pin: pin("ref"),
            pin2: pin("ref2"),
            pin3: pin("ref3"),
            pin4: pin("ref4"),
            pico: base.join("pico"),
            n,
            _dir: dir,
        })
    }
}

/// One selftest run: its fixtures, what failed, and what the runs it made printed.
struct Sel<'a> {
    fx: &'a Fx,
    own_candidates: &'a BTreeSet<String>,
    failures: Vec<String>,
    report: Report,
}

/// Budgets of zero, with the two legacy budgets given (`verdict`'s defaults).
fn zero(line: usize, bare: usize) -> Budgets {
    Budgets {
        line,
        bare,
        rootless_line: 0,
        rootless_bare: 0,
        rootless_stale_line: 0,
        residue: BTreeMap::new(),
        rootless_total: 0,
        pico_line: 0,
        pico_bare: 0,
        basename_line: 0,
    }
}

/// `budgets` with `change` made.
fn with(mut budgets: Budgets, change: impl FnOnce(&mut Budgets)) -> Budgets {
    change(&mut budgets);
    budgets
}

/// A residue table of one row.
fn row(seg: &str, n: usize) -> BTreeMap<String, usize> {
    BTreeMap::from([(seg.to_string(), n)])
}

impl<'a> Sel<'a> {
    fn new(fx: &'a Fx, own_candidates: &'a BTreeSet<String>) -> Sel<'a> {
        Sel {
            fx,
            own_candidates,
            failures: Vec::new(),
            report: Report::default(),
        }
    }

    fn fail(&mut self, failure: impl Into<String>) {
        self.failures.push(failure.into());
    }

    /// `scan_text`: `body` as one file, resolved against `pin` (the first fixture's by default).
    fn scan_text(
        &self,
        body: &str,
        loc: Option<&RootlessLoc>,
        pin: Option<&Pin>,
    ) -> (Counts, Vec<Finding>) {
        scan(
            &[Cited::new("f.rs", body)],
            Some(pin.unwrap_or(&self.fx.pin)),
            loc,
        )
    }

    /// `floc`: the first fixture's declared-segment directories.
    fn floc(&self) -> RootlessLoc {
        rootless_locations(&self.fx.pin)
    }

    /// `verdict`: `run`'s exit code, its output kept as the script's selftest prints it.
    fn verdict(&mut self, tree: &Tree, pin: Option<&Pin>, resolve: bool, budgets: Budgets) -> u8 {
        let report = run(tree, pin, resolve, &budgets);
        append(&mut self.report, &report);
        report.code
    }

    /// `refusal`: what such a run prints on stderr, not kept.
    fn refusal(&self, tree: &Tree, budgets: Budgets) -> String {
        run(tree, Some(&self.fx.pin), true, &budgets).stderr
    }

    /// The rows of one table: `(label, got, want)`.
    fn rows(&mut self, rows: Vec<(&str, u8, u8)>) {
        for (label, got, want) in rows {
            if got != want {
                self.fail(format!("run() on {label}: expected rc={want}, got {got}"));
            }
        }
    }
}

/// A fixture tree: `f.rs` holding `body` and the files of `more`.
fn repo(body: &str, more: &[(&str, &str)]) -> Tree {
    let mut files = vec![("f.rs", body)];
    files.extend_from_slice(more);
    Tree::in_memory(&files, None)
}

/// The repr of a `rootless_locations` value.
fn loc_repr(pin: &Pin, bases: Option<&Vec<String>>) -> String {
    let Some(bases) = bases else {
        return "None".to_string();
    };
    let items: Vec<String> = bases
        .iter()
        .map(|b| {
            let path = if b.is_empty() {
                pin.shown().to_string()
            } else {
                join_path(pin.shown(), b)
            };
            format!("PosixPath({})", py::py_repr_str(&path))
        })
        .collect();
    match items.len() {
        1 => format!("({},)", items[0]),
        _ => format!("({})", items.join(", ")),
    }
}

/// The repr of a sorted set of names.
fn sorted_repr<'s>(items: impl IntoIterator<Item = &'s String>) -> String {
    let set: BTreeSet<&String> = items.into_iter().collect();
    let list: Vec<&String> = set.into_iter().collect();
    crate::text::py_str_list(&list)
}

/// The repr of a `bool`.
fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

/// The selftest's cases, in the script's order; each is a cargo test too.
const CASES: &[(&str, fn(&mut Sel))] = &[
    ("rootless_locations", case_rootless_locations),
    ("rooted_scan", case_rooted_scan),
    ("absent_marker", case_absent_marker),
    ("rootless_axis", case_rootless_axis),
    ("rootless_ambiguity", case_rootless_ambiguity),
    ("candidates", case_candidates),
    ("removed_marker", case_removed_marker),
    ("roots_missing", case_roots_missing),
    ("own_source", case_own_source),
    ("empty_fixture", case_empty_fixture),
    ("run_verdicts", case_run_verdicts),
    ("run_wiring", case_run_wiring),
    ("run_readme", case_run_readme),
    ("residue_exposure", case_residue_exposure),
    ("pico_axis", case_pico_axis),
    ("pico_run", case_pico_run),
    ("resolve_mode", case_resolve_mode),
    ("resolved_spans", case_resolved_spans),
];

fn case_rootless_locations(s: &mut Sel) {
    let seg = ROOTLESS_SEGMENTS[0];
    let floc = s.floc();
    if floc.get(seg).map_or(0, Vec::len) != 1 {
        let got = loc_repr(&s.fx.pin, floc.get(seg));
        s.fail(format!(
            "the fixture ref has one `{seg}` directory but rootless_locations() reported {got}"
        ));
    }
    if rootless_locations(&s.fx.pin2).get(seg).map_or(0, Vec::len) != 2 {
        s.fail(format!(
            "two `{seg}` directories must BOTH be returned -- collapsing them to one is the \
             gate guessing which was meant, and dropping them both would make the segment \
             undeclarable again (open debt 649)"
        ));
    }
    if rootless_locations(&s.fx.pin3).get(seg) != Some(&Vec::new()) {
        s.fail(format!(
            "a pin with no `{seg}` directory must yield an EMPTY tuple, which is what `run` \
             fails the declaration on"
        ));
    }
}

fn case_rooted_scan(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let (c, f) = s.scan_text(&format!("// `{}:2`\n", n.unicast), None, None);
    if !f.is_empty() {
        s.fail(format!("a mid-path match leaked: {}", findings_repr(&f)));
    }
    if c.line != 1 {
        s.fail(format!("expected 1 line-form, got {}", c.repr()));
    }
    let (_, f) = s.scan_text(&format!("// {}:99\n", n.unicast), None, None);
    if f.is_empty() {
        s.fail("a line past EOF did not red");
    }
    let (_, f) = s.scan_text(&format!("// {}:5\n", n.gone), None, None);
    if f.is_empty() {
        s.fail("a gone path in line form did not red");
    }
    let (c, f) = s.scan_text(&format!("// see {} for the fsm\n", n.gone), None, None);
    if f.is_empty() {
        s.fail("a gone path in bare form did not red");
    }
    if c.bare != 1 {
        s.fail(format!("expected 1 bare, got {}", c.repr()));
    }
    let (c, f) = s.scan_text(&format!("// `{}` @ `fn keeper()`\n", n.unicast), None, None);
    if !f.is_empty() {
        s.fail(format!("a resolving anchor red: {}", findings_repr(&f)));
    }
    if (c.anchored, c.bare, c.line) != (1, 0, 0) {
        s.fail(format!(
            "anchored occurrence was double-counted: {}",
            c.repr()
        ));
    }
    for (place, fixture) in [
        (
            "before",
            format!("/// `{}`\n/// @ `fn keeper()`\n", n.unicast),
        ),
        (
            "after",
            format!("/// `{}` @\n/// `fn keeper()`\n", n.unicast),
        ),
    ] {
        let (c, f) = s.scan_text(&fixture, None, None);
        if !f.is_empty() {
            s.fail(format!(
                "an anchor wrapped {place} the `@` red: {}",
                findings_repr(&f)
            ));
        }
        if (c.anchored, c.bare, c.line) != (1, 0, 0) {
            s.fail(format!(
                "an anchor wrapped {place} the `@` was not read as one: {}",
                c.repr()
            ));
        }
    }
    let (_, f) = s.scan_text(
        &format!("// `{}` @ `fn vanished()`\n", n.unicast),
        None,
        None,
    );
    if f.is_empty() {
        s.fail("an anchor with a missing needle did not red");
    }
    let (_, f) = s.scan_text(&format!("// `{}` @ `fn a()`\n", n.gone), None, None);
    if f.is_empty() {
        s.fail("an anchor on a gone file did not red");
    }
}

fn case_absent_marker(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let floc = s.floc();
    let (c, f) = s.scan_text(
        &format!("// `{}` @ ABSENT `fn vanished()`\n", n.unicast),
        Some(&floc),
        None,
    );
    if c.absent != 1 || !f.is_empty() {
        s.fail(format!(
            "an ABSENT claim that HOLDS must count and not red: {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
    if c.bare != 0 {
        s.fail(format!(
            "an ABSENT claim was ALSO charged as bare -- the form one gate defines cannot be \
             fined by another: {}",
            c.repr()
        ));
    }
    let back = format!("// `{}` @ ABSENT `fn keeper()`\n", n.unicast);
    let (_, f) = s.scan_text(&back, Some(&floc), None);
    if f.len() != 1 {
        s.fail(format!(
            "a needle that came BACK did not red, which is the only direction this form exists \
             to catch: {}",
            findings_repr(&f)
        ));
    }
    let (_, f) = s.scan_text(
        &format!("// `{}` @ ABSENT `fn keeper()`\n", n.gone),
        Some(&floc),
        None,
    );
    if f.len() != 1 {
        s.fail(format!(
            "ABSENT on a path the pin does not have at all did not red -- that claim wants the \
             REMOVED marker: {}",
            findings_repr(&f)
        ));
    }
    let (c, f) = s.scan_text(&back, None, None);
    if c.absent != 1 || !f.is_empty() {
        s.fail(format!(
            "the form arm resolved the ABSENT axis: {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
}

fn case_rootless_axis(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let floc = s.floc();
    let (c, _) = s.scan_text(&format!("// {}:1\n", n.rooted_rl), Some(&floc), None);
    if (c.line, c.rootless_line, c.rootless_bare) != (1, 0, 0) {
        s.fail(format!(
            "a root-anchored LINE citation was also counted on the root-less axis: {}",
            c.repr()
        ));
    }
    let (c, _) = s.scan_text(
        &format!("// see {} for it\n", n.rooted_rl),
        Some(&floc),
        None,
    );
    if (c.bare, c.rootless_line, c.rootless_bare) != (1, 0, 0) {
        s.fail(format!(
            "a root-anchored BARE citation was also counted on the root-less axis: {}",
            c.repr()
        ));
    }
    let (c, _) = s.scan_text(
        &format!("// `{}` @ `fn hat_keeper()`\n", n.rooted_rl),
        Some(&floc),
        None,
    );
    if (c.anchored, c.rootless_line, c.rootless_bare) != (1, 0, 0) {
        s.fail(format!(
            "a ROOT-ANCHORED citation was also counted on the root-less axis: {}",
            c.repr()
        ));
    }
    let (c, f) = s.scan_text(&format!("// {}:1\n", n.rl), Some(&floc), None);
    if (c.rootless_line, c.line, c.bare, c.anchored) != (1, 0, 0, 0) {
        s.fail(format!(
            "a root-less line citation was misfiled: {}",
            c.repr()
        ));
    }
    if !f.is_empty() {
        s.fail(format!(
            "a resolving root-less citation red: {}",
            findings_repr(&f)
        ));
    }
    let (c, _) = s.scan_text(&format!("// see {} for it\n", n.rl), Some(&floc), None);
    if (c.rootless_bare, c.bare) != (1, 0) {
        s.fail(format!(
            "a root-less bare citation was misfiled: {}",
            c.repr()
        ));
    }
    let (_, f) = s.scan_text(&format!("// {}:1\n", n.rl_gone), Some(&floc), None);
    if f.is_empty() {
        s.fail("a root-less citation of a GONE path did not red");
    }
    let (c, f) = s.scan_text(&format!("// {}:99\n", n.rl), Some(&floc), None);
    if !f.is_empty() {
        s.fail(format!(
            "a root-less stale LINE produced a finding: {}",
            findings_repr(&f)
        ));
    }
    if c.rootless_stale_line != 1 {
        s.fail(format!(
            "a root-less stale LINE was not counted: {}",
            c.repr()
        ));
    }
    let (c, f) = s.scan_text(&format!("// {}:1\n", n.rl_gone), None, None);
    if c.rootless_line != 1 || !f.is_empty() {
        s.fail(format!(
            "the form arm resolved the root-less axis: {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
}

fn case_rootless_ambiguity(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let loc2 = rootless_locations(&s.fx.pin2);
    let (_, f) = s.scan_text(&format!("// {}:1\n", n.rl), Some(&loc2), Some(&s.fx.pin2));
    match f.first() {
        None => s.fail(
            "a root-less citation whose file exists under BOTH of its segment's pin directories \
             did not red -- the gate resolved an ambiguous claim, which is guessing",
        ),
        Some(first) if !first.detail.contains("does not say which one it means") => {
            s.fail(format!(
                "an ambiguous root-less citation red for the wrong reason: {}",
                first.detail
            ))
        }
        Some(_) => {}
    }
    let (_, f) = s.scan_text(
        &format!("// {}:1\n", n.rl_gone),
        Some(&loc2),
        Some(&s.fx.pin2),
    );
    if !f
        .first()
        .is_some_and(|x| x.detail.contains("exists under none of"))
    {
        s.fail(format!(
            "a gone path under a multi-directory segment did not red as gone: {}",
            findings_repr(&f)
        ));
    }
    let loc3 = rootless_locations(&s.fx.pin3);
    let (_, f) = s.scan_text(&format!("// {}:1\n", n.rl), Some(&loc3), Some(&s.fx.pin3));
    if !f
        .first()
        .is_some_and(|x| x.detail.contains("not a directory at the pin at all"))
    {
        s.fail(format!(
            "a declared segment absent from the pin did not red as a subjectless declaration: {}",
            findings_repr(&f)
        ));
    }
    let floc = s.floc();
    let (_, f) = s.scan_text(&format!("// {}:1\n", n.rl), Some(&floc), None);
    if !f.is_empty() {
        s.fail(format!(
            "the unambiguous control citation red under a one-directory segment: {}",
            findings_repr(&f)
        ));
    }
}

/// The candidate cases' tree: one file under `src/`.
fn cand(body: &str) -> (Vec<Cited>, HashSet<String>) {
    let rel = p(&["src", "f.rs"]);
    (
        vec![Cited::new(&rel, body)],
        own_directory_names(&[rel.as_str()]),
    )
}

fn case_candidates(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let seg = ROOTLESS_SEGMENTS[0];
    let (files, own) = cand(&format!("// `{}` @ `fn hat_keeper()`\n", n.rooted_rl));
    let got = rootless_candidates(&files, &own);
    if !got.contains(seg) {
        s.fail(format!(
            "the derivation did not propose `{seg}` from a root-anchored citation that names \
             it: {}",
            sorted_repr(&got)
        ));
    }
    if got.contains("src") {
        s.fail(
            "the derivation proposed `src`, which is a directory of the scanned tree -- ours, \
             not upstream's",
        );
    }
    let (files, own) = cand("// nothing upstream here\n");
    if !rootless_candidates(&files, &own).is_empty() {
        s.fail("the derivation invented a candidate from no citation");
    }
    let (files, own) = cand(&format!(
        "// `{}` @ `fn hat_keeper()`\n// `{}` @ `fn other_keeper()`\n// {}:1\n// {}:1\n",
        n.rooted_rl, n.rooted_other, n.rl, n.rl_other
    ));
    let got = rootless_undeclared(&files, &own);
    if got != 1 {
        s.fail(format!(
            "the residue must count the UNDECLARED segment only (1 here: the `{OTHER}` token, \
             not the declared `{seg}` one), got {got}"
        ));
    }
    let (files, own) = cand(&format!(
        "// `{}` @ `fn hat_keeper()`\n// {}:1\n",
        n.rooted_rl,
        p(&["sce-build", "src", "generator.rs"])
    ));
    if rootless_undeclared(&files, &own) != 0 {
        s.fail(
            "the residue counted a token whose segment no root-anchored citation proposes -- \
             that is how a non-upstream path gets in",
        );
    }
}

fn case_removed_marker(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let floc = s.floc();
    let (c, f) = s.scan_text(&n.mark, Some(&floc), None);
    if c.gone != 1 {
        s.fail(format!("an absence marker was not counted: {}", c.repr()));
    }
    if !f.is_empty() {
        s.fail(format!("a TRUE absence marker red: {}", findings_repr(&f)));
    }
    if (c.bare, c.line, c.anchored) != (0, 0, 0) {
        s.fail(format!(
            "a marked path was ALSO counted in another bucket: {}",
            c.repr()
        ));
    }
    let (c, _) = s.scan_text(
        &format!("// see `{}` @ REMOVED for the fsm\n", n.gone),
        Some(&floc),
        None,
    );
    if (c.gone, c.bare) != (1, 0) {
        s.fail(format!(
            "a ROOTED absence marker leaked into the bare bucket: {}",
            c.repr()
        ));
    }
    let back = format!("// `{}` @ REMOVED\n", n.unicast);
    let (_, f) = s.scan_text(&back, Some(&floc), None);
    if f.is_empty() {
        s.fail(
            "a marker on a path the pin STILL HAS did not red -- the absence arm only grades in \
             one direction",
        );
    }
    let (c, f) = s.scan_text(
        &format!("// `{}` @ REMOVED\n", n.rl_gone),
        Some(&floc),
        None,
    );
    if c.gone != 1 || !f.is_empty() {
        s.fail(format!(
            "a root-less absence marker misbehaved: {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
    let (c, f) = s.scan_text(&back, None, None);
    if c.gone != 1 || !f.is_empty() {
        s.fail(format!(
            "the form arm resolved an absence marker: {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
}

fn case_roots_missing(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let (files, _) = cand(&format!("// {}:1\n", p(&["ci", "x.rs"])));
    let got = upstream_roots_missing(&files, &s.fx.pin);
    if got != BTreeSet::from(["ci".to_string()]) {
        s.fail(format!(
            "an undeclared pin root the tree cites was not reported: {}",
            sorted_repr(&got)
        ));
    }
    let (files, _) = cand("// nothing upstream here\n");
    if !upstream_roots_missing(&files, &s.fx.pin).is_empty() {
        s.fail(
            "an undeclared pin root with NO citation was reported -- that demands a root with \
             no subject, which is the residual R311y794 removed from the SPDX list",
        );
    }
    let (files, _) = cand(&format!("// {}:1\n", n.unicast));
    if !upstream_roots_missing(&files, &s.fx.pin).is_empty() {
        s.fail("a DECLARED root's citation was reported as missing");
    }
    static WORDS: LazyLock<Re> = LazyLock::new(|| Re::new(r"\w+", pyre::NONE));
    let alternation = path_pattern();
    let head = alternation.split('/').next().unwrap_or("");
    let strays: BTreeSet<String> = WORDS
        .findall(head)
        .into_iter()
        .filter(|w| !UPSTREAM_ROOTS.contains(&w.as_str()))
        .collect();
    if strays.is_empty() {
        s.fail(
            "no hyphenated root remains, so this row pins nothing -- either restore one or \
             delete the row rather than leaving it vacuous",
        );
    }
    for stray in &strays {
        let (files, own) = cand(&format!(
            "// `{}` @ `fn x()`\n",
            p(&["io", "zenoh-transport", "src", stray, "probe.rs"])
        ));
        if !rootless_candidates(&files, &own).contains(stray) {
            s.fail(format!(
                "`{stray}` is a stray tail of a hyphenated root and was NOT proposed as a \
                 candidate -- the root list is being re-parsed instead of read, which hides \
                 that segment's residue"
            ));
        }
    }
}

/// This file, which every arm of the gate scans.
const OWN: &str = include_str!("upstream_citation_anchor_gate.rs");

fn case_own_source(s: &mut Sel) {
    let leaked: Vec<String> = [
        &*BARE_CITE,
        &*LINE_CITE,
        &*ROOTLESS_BARE_CITE,
        &*ROOTLESS_LINE_CITE,
    ]
    .iter()
    .flat_map(|form| form.finditer(OWN))
    .map(|m| m.g(1).to_string())
    .collect();
    if !leaked.is_empty() {
        s.fail(format!(
            "this file writes upstream path literal(s) {}; assemble them from segments so the \
             gate does not cite upstream",
            sorted_repr(&leaked)
        ));
    }
    let mut unmarked = String::new();
    let mut last = 0;
    for m in GONE_CITE.finditer(OWN) {
        unmarked.push_str(&OWN[last..m.start]);
        last = m.end;
    }
    unmarked.push_str(&OWN[last..]);
    let own_seg: Vec<String> = ANY_TOKEN
        .finditer(&unmarked)
        .into_iter()
        .filter(|m| s.own_candidates.contains(m.g(1)))
        .map(|m| m.g(0).to_string())
        .collect();
    if !own_seg.is_empty() {
        s.fail(format!(
            "this file writes path literal(s) the RESIDUE counts {}; describe them in prose or \
             assemble them -- a gate that cites upstream in its own comments grades itself",
            sorted_repr(&own_seg)
        ));
    }
}

fn case_empty_fixture(s: &mut Sel) {
    let (c, _) = s.scan_text("// nothing to see\n", None, None);
    if c.anchored + c.line + c.bare != 0 {
        s.fail("the empty fixture was not empty");
    }
}

fn case_run_verdicts(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let anchor = format!("// `{}` @ `fn keeper()`\n", n.unicast);
    let empty = Tree::in_memory(&[], None);
    let line = repo(&format!("// {}:1\n{}", n.unicast, n.mark), &[]);
    let anchored = repo(&format!("{anchor}{}", n.mark), &[]);
    let mixed = repo(&format!("{anchor}// {}:1\n{}", n.unicast, n.mark), &[]);
    let dead = repo(
        &format!("{anchor}// `{}` @ `fn vanished()`\n{}", n.unicast, n.mark),
        &[],
    );
    let rootless = repo(
        &format!(
            "// `{}` @ `fn hat_keeper()`\n// {}:1\n{}",
            n.rooted_rl, n.rl, n.mark
        ),
        &[],
    );
    let residue = repo(
        &format!(
            "// `{}` @ `fn other_keeper()`\n// {}:1\n{}",
            n.rooted_other, n.rl_other, n.mark
        ),
        &[],
    );
    let unmarked = repo(&anchor, &[]);
    let marked_residue = repo(
        &format!(
            "// `{}` @ `fn other_keeper()`\n// `{}` @ REMOVED\n",
            n.rooted_other, n.rl_other_gone
        ),
        &[],
    );
    let pin = Some(&fx.pin);
    let rows = vec![
        (
            "a population of zero",
            s.verdict(&empty, pin, true, Budgets::tree()),
            1,
        ),
        (
            "no anchored citation",
            s.verdict(&line, pin, true, zero(1, 0)),
            1,
        ),
        (
            "a budget exceeded",
            s.verdict(&mixed, pin, true, zero(0, 0)),
            1,
        ),
        (
            "a budget undershot",
            s.verdict(&mixed, pin, true, zero(9, 0)),
            1,
        ),
        (
            "the mixed fixture otherwise clean",
            s.verdict(&mixed, pin, true, zero(1, 0)),
            0,
        ),
        (
            "a dead needle, findings the only guard",
            s.verdict(&dead, pin, true, zero(0, 0)),
            1,
        ),
        (
            "no checkout, resolving",
            s.verdict(&anchored, None, true, zero(0, 0)),
            1,
        ),
        (
            "a clean tree",
            s.verdict(&anchored, pin, true, zero(0, 0)),
            0,
        ),
        (
            "a root-less tree on all four budgets",
            s.verdict(
                &rootless,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.rootless_line = 1;
                    b.rootless_total = 1;
                }),
            ),
            0,
        ),
        (
            "the root-less line budget exceeded",
            s.verdict(&rootless, pin, true, zero(0, 0)),
            1,
        ),
        (
            "the root-less line budget undershot",
            s.verdict(
                &rootless,
                pin,
                true,
                with(zero(0, 0), |b| b.rootless_line = 9),
            ),
            1,
        ),
        (
            "the root-less stale-line ratchet, off by one",
            s.verdict(
                &rootless,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.rootless_line = 1;
                    b.rootless_stale_line = 1;
                    b.rootless_total = 1;
                }),
            ),
            1,
        ),
        (
            "the residue ratchet on budget",
            s.verdict(
                &residue,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.residue = row(OTHER, 1);
                    b.rootless_total = 1;
                }),
            ),
            0,
        ),
        (
            "the residue ratchet off budget",
            s.verdict(&residue, pin, true, zero(0, 0)),
            1,
        ),
        (
            "the conservation ratchet, total too low",
            s.verdict(
                &rootless,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.rootless_line = 1;
                    b.rootless_total = 0;
                }),
            ),
            1,
        ),
        (
            "the conservation ratchet, total too high",
            s.verdict(
                &residue,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.residue = row(OTHER, 1);
                    b.rootless_total = 2;
                }),
            ),
            1,
        ),
        (
            "an UNMARKED tree reds on the gone==0 guard alone",
            s.verdict(&unmarked, pin, true, zero(0, 0)),
            1,
        ),
        (
            "a MARKED residue-candidate path leaves the residue",
            s.verdict(&marked_residue, pin, true, zero(0, 0)),
            0,
        ),
    ];
    s.rows(rows);
}

/// A `run-ci.sh` that runs the resolution arm.
const WIRED: &str =
    "#!/usr/bin/env bash\nbash scripts/wz-verify.sh upstream_citation_anchor_gate --check --resolve\n";

fn case_run_wiring(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let body = format!("// `{}` @ `fn keeper()`\n{}", n.unicast, n.mark);
    let commented = concat!(
        "#!/usr/bin/env bash\n",
        "#   bash scripts/wz-verify.sh upstream_citation_anchor_gate --check --resolve\n",
        "echo 'the resolution arm used to run here'\n"
    );
    let wired = Tree::in_memory(&[("f.rs", body.as_str())], Some(WIRED));
    let commented = Tree::in_memory(&[("f.rs", body.as_str())], Some(commented));
    let bare = Tree::in_memory(&[("f.rs", body.as_str())], None);
    let rows = vec![
        (
            "the form arm, other arm wired, no checkout",
            s.verdict(&wired, None, false, zero(0, 0)),
            0,
        ),
        (
            "the form arm when run-ci.sh only MENTIONS --resolve in a comment",
            s.verdict(&commented, None, false, zero(0, 0)),
            1,
        ),
        (
            "the form arm when there is no run-ci.sh at all",
            s.verdict(&bare, None, false, zero(0, 0)),
            1,
        ),
        (
            "the RESOLUTION arm, unaffected by the wiring check",
            s.verdict(&bare, Some(&fx.pin), true, zero(0, 0)),
            0,
        ),
    ];
    s.rows(rows);
}

fn case_run_readme(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let rl_net = p(&["net", "runtime", "orchestrator.rs"]);
    let rl_src = p(&["src", "lib.rs"]);
    let rooted_net = p(&["zenoh", "src", "net", "runtime", "orchestrator.rs"]);
    let rooted_src = p(&["commons", "zenoh-protocol", "src", "lib.rs"]);
    let bad = format!(
        "* **That a stock node emits these bytes.** The Scout is wz's own.\n  The scouting \
         initiator builds its Scout with `zid: None`\n  (`{rl_net}:1010-1014`); this file's \
         Scouts do carry one.\n  The version byte `0x09` is zenoh's\n  (`zenoh-protocol` \
         1.10.1, `{rl_src}:31`).\n"
    );
    let fixed = format!(
        "* **That a stock node emits these bytes.** The Scout is wz's own.\n  The scouting \
         initiator builds its Scout with `zid: None`\n  (`{rooted_net}` @ `{NEEDLE_NET}`);\n  \
         this file's Scouts do carry one.\n  The version byte `0x09` is zenoh's\n  \
         (`{rooted_src}` @ `{NEEDLE_SRC}`).\n"
    );
    let anchors =
        format!("// `{rooted_net}` @ `{NEEDLE_NET}`\n// `{rooted_src}` @ `{NEEDLE_SRC}`\n");
    let bad = format!("{bad}{anchors}{}", n.mark);
    let fixed = format!("{fixed}{anchors}{}", n.mark);
    let bad = Tree::in_memory(&[("README.md", bad.as_str())], Some(WIRED));
    let fixed = Tree::in_memory(&[("README.md", fixed.as_str())], Some(WIRED));
    let pin4 = Some(&fx.pin4);
    let rows = vec![
        (
            "README prose with two root-less lines, form arm (the hook's)",
            s.verdict(&bad, None, false, zero(0, 0)),
            1,
        ),
        (
            "README prose with two root-less lines, resolution arm (hosted's)",
            s.verdict(&bad, pin4, true, zero(0, 0)),
            1,
        ),
        (
            "the same two lines once the budgets sit on their count",
            s.verdict(
                &bad,
                pin4,
                true,
                with(zero(0, 0), |b| {
                    b.residue = BTreeMap::from([("net".to_string(), 1), ("src".to_string(), 1)]);
                    b.rootless_total = 2;
                }),
            ),
            0,
        ),
        (
            "the repaired paragraph, form arm",
            s.verdict(&fixed, None, false, zero(0, 0)),
            0,
        ),
        (
            "the repaired paragraph, resolution arm",
            s.verdict(&fixed, pin4, true, zero(0, 0)),
            0,
        ),
    ];
    s.rows(rows);
}

fn case_residue_exposure(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let seg = ROOTLESS_SEGMENTS[0];
    let tokens = format!("// {}:1\n// {}:2\n", n.rl_other, n.rl_other);
    let teacher = format!("// `{}` @ `fn other_keeper()`\n", n.rooted_other);
    let anchor_only = format!("// `{}` @ `fn keeper()`\n{}", n.unicast, n.mark);
    let before = repo(&anchor_only, &[("tokens.rs", tokens.as_str())]);
    let after = repo(
        &anchor_only,
        &[
            ("tokens.rs", tokens.as_str()),
            ("teacher.rs", teacher.as_str()),
        ],
    );
    let teacher_only = repo(&anchor_only, &[("teacher.rs", teacher.as_str())]);
    let exposed = s.refusal(&after, zero(0, 0));
    let pin = Some(&fx.pin);
    let rows = vec![
        (
            "before the teaching citation: tokens alone are not a candidate",
            s.verdict(&before, pin, true, zero(0, 0)),
            0,
        ),
        (
            "a teaching citation that exposes no token costs nothing",
            s.verdict(&teacher_only, pin, true, zero(0, 0)),
            0,
        ),
        (
            "after it, with no row: refused",
            s.verdict(&after, pin, true, zero(0, 0)),
            1,
        ),
        (
            "after it, once the row exists",
            s.verdict(
                &after,
                pin,
                true,
                with(zero(0, 0), |b| {
                    b.residue = row(OTHER, 2);
                    b.rootless_total = 2;
                }),
            ),
            0,
        ),
    ];
    s.rows(rows);
    for (what, needle) in [
        (
            "names the exposed segment",
            format!("NEW candidate segment `{OTHER}`"),
        ),
        (
            "names the file holding the rooted citation that taught it",
            "teacher.rs".to_string(),
        ),
        (
            "names the file holding the exposed tokens, with the count",
            "tokens.rs x2".to_string(),
        ),
        (
            "says the repair is a fixed point",
            "fixed point".to_string(),
        ),
        (
            "does not blame the commit's own text",
            "usually in different files".to_string(),
        ),
    ] {
        if !exposed.contains(&needle) {
            s.fail(format!(
                "the exposure refusal never {what} ({})",
                py::py_repr_str(&needle)
            ));
        }
    }
    if exposed.contains("This commit ADDED one") {
        s.fail(
            "the exposure refusal still says `This commit ADDED one`, the sentence R2755 proved \
             can be false of both commit and text",
        );
    }
    let on = |seg: &str, n: usize, total: usize| {
        with(zero(0, 0), |b| {
            b.residue = row(seg, n);
            b.rootless_total = total;
        })
    };
    let grown = s.refusal(&after, on(OTHER, 1, 1));
    let fell = s.refusal(&after, on(OTHER, 3, 3));
    let gone_seg = s.refusal(&before, on(OTHER, 2, 2));
    let declared = s.refusal(&before, on(seg, 1, 1));
    for (what, text, needle) in [
        (
            "a rising row says it grew",
            &grown,
            format!("segment `{OTHER}` grew from 1 to 2"),
        ),
        (
            "a falling row says to lower it",
            &fell,
            format!("segment `{OTHER}` fell from 3 to 2"),
        ),
        (
            "a row with no candidate behind it says to delete it",
            &gone_seg,
            "no longer a candidate".to_string(),
        ),
        (
            "a row for a DECLARED segment says to delete it",
            &declared,
            "is DECLARED in ROOTLESS_SEGMENTS".to_string(),
        ),
    ] {
        if !text.contains(&needle) {
            s.fail(format!(
                "{what}: refusal lacks {}",
                py::py_repr_str(&needle)
            ));
        }
    }
    let total = s.refusal(&after, with(zero(0, 0), |b| b.residue = row(OTHER, 2)));
    if !total.contains("EXPOSED") {
        s.fail(
            "the conservation refusal does not mention exposure, so a commit that only taught a \
             segment is told it wrote a token",
        );
    }
    let tree = Budgets::tree();
    let dead: Vec<&String> = tree
        .residue
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(s, _)| s)
        .collect();
    let double: Vec<&String> = tree
        .residue
        .keys()
        .filter(|s| ROOTLESS_SEGMENTS.contains(&s.as_str()))
        .collect();
    if !dead.is_empty() || !double.is_empty() {
        s.fail(format!(
            "ROOTLESS_RESIDUE_BY_SEGMENT carries dead rows: zero {}, declared {}",
            crate::text::py_str_list(&dead),
            crate::text::py_str_list(&double)
        ));
    }
}

/// The pico paths the pico cases cite.
fn pico_paths() -> (String, String, String) {
    (
        p(&[PICO_ROOT, "src", "net", "filtering.c"]),
        p(&[PICO_ROOT, "include", "zenoh-pico", "config.h.in"]),
        p(&[PICO_ROOT, "src", "net", "names.c"]),
    )
}

fn case_pico_axis(s: &mut Sel) {
    let fx = s.fx;
    let (src, cfg, names) = pico_paths();
    let pico_text = |body: &str, dir: Option<&Path>| scan_pico(&[Cited::new("f.rs", body)], dir);
    let good = format!("// `{src}` @\n// `int pico_keeper(void)`\n// {src}:2 and {cfg}\n");
    let (c, f) = pico_text(&good, Some(fx.pico.as_path()));
    let one_each = PicoCounts {
        anchored: 1,
        line: 1,
        bare: 1,
    };
    if c != one_each || !f.is_empty() {
        s.fail(format!(
            "pico axis: a wrapped anchor, a line and a template path must count one each with \
             no finding, got {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
    let toml_in = concat!(
        r##"a = "x\"y\u0041" # "\""##,
        "\n",
        r##"b = '\"'"##,
        "\n",
        r##"c = """q\"##,
        "\n",
        r##"   r""""##,
        "\n"
    );
    let toml_want = concat!(
        r##"a = "x"yA" # "\""##,
        "\n",
        r##"b = '\"'"##,
        "\n",
        r##"c = """qr""""##,
        "\n"
    );
    let decoded = toml_decoded(toml_in);
    if decoded != toml_want {
        s.fail(format!(
            "toml_decoded: escapes in basic strings only, comments and literal strings as \
             written: got {}, want {}",
            py::py_repr_str(&decoded),
            py::py_repr_str(toml_want)
        ));
    }
    let quoted = format!("`{names}` @ `const char *uri = \\\"a/b\\\";`");
    for (name, body, want) in [
        ("q.toml", format!("reason = \"{quoted}\"\n"), 0),
        ("q.toml", format!("reason = '{quoted}'\n"), 1),
        ("q.rs", format!("// {quoted}\n"), 1),
    ] {
        let (qc, qf) = scan_pico(&[Cited::new(name, &body)], Some(fx.pico.as_path()));
        if qc.anchored != 1 || qf.len() != want {
            s.fail(format!(
                "pico axis: an escaped-quote needle in {} must count one anchor with {want} \
                 finding(s), got {} {}",
                py::py_repr_str(py::strip(&body)),
                qc.repr(),
                findings_repr(&qf)
            ));
        }
    }
    let at = |line: usize, bare: usize, basename: usize| {
        with(Budgets::tree(), |b| {
            b.pico_line = line;
            b.pico_bare = bare;
            b.basename_line = basename;
        })
    };
    if pico_verdict(&c, &f, 0, true, &at(0, 0, 0)).0 != 1 {
        s.fail("pico axis: budgets of 0 must refuse one line and one bare");
    }
    let on = at(1, 1, 0);
    let (rc, refusals) = pico_verdict(&c, &f, 0, true, &on);
    if rc != 0 {
        s.fail(format!(
            "pico axis: a clean fixture on budget refused: {}",
            crate::text::py_str_list(&refusals)
        ));
    }
    let dead = good.replace("pico_keeper", "pico_gone");
    let (dc, df) = pico_text(&dead, Some(fx.pico.as_path()));
    if pico_verdict(&dc, &df, 0, true, &on).0 != 1 {
        s.fail("pico axis: a DEAD needle did not turn the verdict to 1");
    }
    let (pc, pf) = pico_text(&good.replace(":2 ", ":9 "), Some(fx.pico.as_path()));
    if pico_verdict(&pc, &pf, 0, true, &on).0 != 1 {
        s.fail("pico axis: a line past the end did not refuse");
    }
    let (fc, ff) = pico_text(&dead, None);
    if !ff.is_empty() || fc != c {
        s.fail(format!(
            "pico axis: with no checkout it must count the same and resolve nothing, got {} {}",
            fc.repr(),
            findings_repr(&ff)
        ));
    }
    if pico_verdict(&PicoCounts::default(), &[], 0, true, &on).0 != 1 {
        s.fail("pico axis: a tree that records the submodule and cites none of it must refuse");
    }
    let unanchored = PicoCounts {
        anchored: 0,
        line: 1,
        bare: 1,
    };
    if pico_verdict(&unanchored, &[], 0, false, &on).0 != 0 {
        s.fail("pico axis: a tree with no submodule must not demand an anchor");
    }
    let body = ["// ", "orchestrator.rs", ":", "12 and ", "f.rs", ":", "3\n"].concat();
    let names = HashSet::from(["f.rs".to_string()]);
    let got = scan_basenames(&[Cited::new("f.rs", &body)], &names);
    if got != 1 {
        s.fail(format!(
            "basename axis: one foreign name expected, got {got}"
        ));
    }
    if pico_verdict(&one_each, &[], got, true, &on).0 != 1 {
        s.fail("basename axis: one token over a budget of 0 did not refuse");
    }
    if pico_verdict(&one_each, &[], got, true, &at(1, 1, 2)).0 != 1 {
        s.fail("basename axis: one token under a budget of 2 did not refuse");
    }
}

fn case_pico_run(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let (src, _, _) = pico_paths();
    let tree = repo(
        &format!("// `{}` @ `fn keeper()`\n// {src}:2\n{}", n.unicast, n.mark),
        &[],
    );
    let pin = Some(&fx.pin);
    let rows = vec![
        (
            "a pico line over a budget of 0",
            s.verdict(&tree, pin, true, zero(0, 0)),
            1,
        ),
        (
            "a pico line on budget",
            s.verdict(&tree, pin, true, with(zero(0, 0), |b| b.pico_line = 1)),
            0,
        ),
    ];
    s.rows(rows);
    if PICO_BARE_CITE.search(OWN) || PICO_LINE_CITE.search(OWN) || PICO_ANCHOR_CITE.search(OWN) {
        s.fail(
            "this file writes a pico path literal; assemble it from segments so the gate does \
             not cite the submodule",
        );
    }
}

/// The repr of `resolve_mode`'s answer.
fn mode_repr(mode: (bool, Option<&str>)) -> String {
    let notice = mode.1.map_or_else(|| "None".to_string(), py::py_repr_str);
    format!("({}, {notice})", py_bool(mode.0))
}

fn case_resolve_mode(s: &mut Sel) {
    for (label, got, want) in [
        (
            "neither flag",
            resolve_mode(false, false, false),
            (false, None),
        ),
        (
            "neither flag, pin present",
            resolve_mode(false, false, true),
            (false, None),
        ),
        (
            "--resolve with a pin",
            resolve_mode(true, false, true),
            (true, None),
        ),
        (
            "--resolve with NO pin still demands resolution",
            resolve_mode(true, false, false),
            (true, None),
        ),
        (
            "--resolve-if-pinned with a pin resolves",
            resolve_mode(false, true, true),
            (true, None),
        ),
        (
            "--resolve-if-pinned with NO pin announces",
            resolve_mode(false, true, false),
            (false, Some(FORM_ONLY_NOTICE)),
        ),
        (
            "both flags with NO pin: explicit wins",
            resolve_mode(true, true, false),
            (true, None),
        ),
    ] {
        if got != want {
            s.fail(format!(
                "resolve_mode on {label}: expected {}, got {}",
                mode_repr(want),
                mode_repr(got)
            ));
        }
    }
}

fn case_resolved_spans(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let wz_path = p(&["crates", "wz-probe", "src", "lib.rs"]);
    let probe = format!(
        "`{}` @ `fn keeper(` then {} beside {} and {wz_path}",
        n.unicast, n.rl, n.rl_other
    );
    let spans = resolved_spans(&probe);
    let graded = |token: &str| {
        let at = probe.find(token).unwrap_or(0);
        spans
            .iter()
            .any(|(a, b)| *a <= at && at + token.len() <= *b)
    };
    let placed = [
        graded(&n.unicast),
        graded(&n.rl),
        graded(&n.rl_other),
        graded(&wz_path),
    ];
    if placed != [true, true, false, false] {
        let shown: Vec<&str> = placed.iter().map(|b| py_bool(*b)).collect();
        s.fail(format!(
            "resolved_spans graded (anchored, declared root-less, residue, wz) as ({}), \
             expected (True, True, False, False)",
            shown.join(", ")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The candidate segments the own-source case is judged against without a tree: every
    /// segment the budgets name and every declared one, which are the candidates the tree had
    /// when the budgets were measured.
    fn proxy_candidates() -> BTreeSet<String> {
        Budgets::tree()
            .residue
            .into_keys()
            .chain(ROOTLESS_SEGMENTS.iter().map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "upstream_citation_anchor_gate");
    }

    fn holds(name: &str) {
        let (_, case) = CASES
            .iter()
            .find(|(n, _)| *n == name)
            .expect("a case of that name");
        let fx = Fx::new().expect("the fixtures");
        let own = proxy_candidates();
        let mut sel = Sel::new(&fx, &own);
        case(&mut sel);
        assert_eq!(sel.failures, Vec::<String>::new());
    }

    #[test]
    fn rootless_locations_returns_every_directory_of_a_segment() {
        holds("rootless_locations");
    }

    #[test]
    fn rooted_scan_buckets_and_resolves_each_form() {
        holds("rooted_scan");
    }

    #[test]
    fn absent_marker_counts_once_and_reds_only_a_needle_that_came_back() {
        holds("absent_marker");
    }

    #[test]
    fn rootless_axis_files_each_form_once_and_resolves_it() {
        holds("rootless_axis");
    }

    #[test]
    fn rootless_axis_refuses_an_ambiguous_or_subjectless_citation() {
        holds("rootless_ambiguity");
    }

    #[test]
    fn candidates_come_from_rooted_citations_only() {
        holds("candidates");
    }

    #[test]
    fn removed_marker_counts_once_and_reds_a_path_that_came_back() {
        holds("removed_marker");
    }

    #[test]
    fn roots_missing_names_a_cited_undeclared_root_only() {
        holds("roots_missing");
    }

    #[test]
    fn own_source_cites_nothing() {
        holds("own_source");
    }

    #[test]
    fn empty_fixture_counts_nothing() {
        holds("empty_fixture");
    }

    #[test]
    fn run_verdicts_hold_every_budget_both_ways() {
        holds("run_verdicts");
    }

    #[test]
    fn run_form_arm_refuses_a_resolution_arm_wired_to_nothing() {
        holds("run_wiring");
    }

    #[test]
    fn run_grades_readme_prose_in_both_arms() {
        holds("run_readme");
    }

    #[test]
    fn residue_refusal_names_the_exposing_file_and_each_row() {
        holds("residue_exposure");
    }

    #[test]
    fn pico_axis_counts_resolves_and_holds_its_budgets() {
        holds("pico_axis");
    }

    #[test]
    fn pico_run_holds_the_pico_line_budget() {
        holds("pico_run");
    }

    #[test]
    fn resolve_mode_lets_the_explicit_flag_win() {
        holds("resolve_mode");
    }

    #[test]
    fn resolved_spans_cover_anchored_and_declared_paths_only() {
        holds("resolved_spans");
    }

    #[test]
    fn selftest_passes_every_case_and_prints_the_scripts_words() {
        let report = selftest_with(&proxy_candidates());
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.ends_with(&format!("{PASSED}\n")));
        assert!(!report.stderr.contains("SELFTEST FAIL"));
        assert_eq!(CASES.len(), 18);
    }

    /// The forms a token search is used for find what the whole-text search finds.
    #[test]
    fn a_token_search_finds_what_the_whole_text_search_finds() {
        let rooted = p(&["io", "a-b", "x.rs"]);
        let rootless = p(&[ROOTLESS_SEGMENTS[1], "y", "z.rs"]);
        let pico = p(&[PICO_ROOT, "src", "w.c"]);
        let text = format!(
            "{rooted}:12 ({rooted}) `{rootless}`\n\t{rootless}:3,{pico}:4 x{rooted} \
             {pico} {pico}x.h {rooted}:{} and {}:{}\n",
            "\u{0661}\u{0662}",
            ["main", "rs"].join("."),
            7
        );
        for form in [
            &*LINE_CITE,
            &*BARE_CITE,
            &*ROOTLESS_LINE_CITE,
            &*ROOTLESS_BARE_CITE,
            &*ANY_TOKEN,
            &*PICO_LINE_CITE,
            &*PICO_BARE_CITE,
            &*BASENAME_LINE_CITE,
        ] {
            let tokens: Vec<(usize, usize, String)> = form
                .finditer(&text)
                .into_iter()
                .map(|h| (h.start, h.end, h.g(1).to_string()))
                .collect();
            let whole: Vec<(usize, usize, String)> = form
                .re
                .finditer(&text)
                .into_iter()
                .map(|m| (m.start(), m.end(), m.g(1).to_string()))
                .collect();
            assert!(!whole.is_empty());
            assert_eq!(tokens, whole);
        }
    }

    #[test]
    fn a_removal_marker_ends_at_a_word_boundary() {
        let path = p(&["io", "x.rs"]);
        let count = |text: String| GONE_CITE.finditer(&text).len();
        assert_eq!(count(format!("`{path}` @ REMOVED.")), 1);
        assert_eq!(count(format!("`{path}` @ REMOVED")), 1);
        assert_eq!(count(format!("`{path}` @ REMOVEDX `{path}` @ REMOVED")), 1);
        assert_eq!(count(format!("`{path}` @ REMOVED_x")), 0);
    }

    #[test]
    fn a_line_number_is_read_as_python_reads_it() {
        assert_eq!(PyInt::parse("0012").to_string(), "12");
        assert_eq!(PyInt::parse("\u{0661}\u{0662}").to_string(), "12");
        assert!(PyInt::parse("100000000000000000000000").exceeds(usize::MAX));
        assert!(!PyInt::parse("3").exceeds(3));
        assert!(PyInt::parse("4").exceeds(3));
    }

    #[test]
    fn a_path_is_written_as_pathlib_writes_it() {
        assert_eq!(pathlib_str("//a/b"), "//a/b");
        assert_eq!(pathlib_str("///a"), "/a");
        assert_eq!(pathlib_str("a/./b/"), "a/b");
        assert_eq!(pathlib_str(""), ".");
        assert_eq!(pathlib_parent("/a"), "/");
        assert_eq!(pathlib_parent("a"), ".");
        assert_eq!(join_path("/", "x"), "/x");
        assert_eq!(suffix("a/b.toml"), ".toml");
        assert_eq!(suffix("a/.toml"), "");
    }

    #[test]
    fn a_pin_globs_every_directory_in_walk_order() {
        let dir = wz_corpus::scratch::TempDir::new("wz-upstream-citation-glob-").unwrap();
        let file = p(&["x", "q.rs"]);
        let under = |d: &[&str]| p(&[&p(d), &file]);
        let all = [
            under(&["a"]),
            under(&["b"]),
            file.clone(),
            under(&["c", "d"]),
        ];
        for rel in &all {
            let path = dir.path.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "\n").unwrap();
        }
        let pin = Pin::at(&dir.path.to_string_lossy());
        let mut got = pin.glob(&file);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0], file);
        got.sort();
        let mut want = all.to_vec();
        want.sort();
        assert_eq!(got, want);
        let back = p(&["x", "..", &file]);
        assert_eq!(pin.glob(&back)[0], back);
        assert!(pin.glob(&p(&["q.rs", "x"])).is_empty());
    }

    fn parsed(argv: &[&str]) -> Parsed {
        parse(&argv.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    fn error(message: &str) -> Parsed {
        Parsed::Error(message.to_string())
    }

    #[test]
    fn the_arguments_are_read_as_argparse_reads_them() {
        assert_eq!(parsed(&[]), Parsed::Args(Args::default()));
        assert_eq!(parsed(&["--check"]), Parsed::Args(Args::default()));
        assert_eq!(
            parsed(&["--r"]),
            error("ambiguous option: --r could match --resolve, --resolve-if-pinned")
        );
        assert_eq!(
            parsed(&["-h", "--r"]),
            error("ambiguous option: --r could match --resolve, --resolve-if-pinned")
        );
        assert_eq!(
            parsed(&["--prose"]),
            Parsed::Args(Args {
                prose: Some(Vec::new()),
                ..Args::default()
            })
        );
        assert_eq!(
            parsed(&["--prose", "a", "b", "--check", "c"]),
            error("unrecognized arguments: c")
        );
        assert_eq!(
            parsed(&["--prose=x", "y"]),
            error("unrecognized arguments: y")
        );
        assert_eq!(parsed(&["--", "x"]), error("unrecognized arguments: -- x"));
        assert_eq!(
            parsed(&["--check", "--", "x"]),
            error("unrecognized arguments: -- x")
        );
        assert_eq!(
            parsed(&["--check=1"]),
            error("argument --check: ignored explicit argument '1'")
        );
        assert_eq!(
            parsed(&["--prose", "-x"]),
            error("unrecognized arguments: -x")
        );
        assert_eq!(
            parsed(&["--resolve-"]),
            Parsed::Args(Args {
                resolve_if_pinned: true,
                ..Args::default()
            })
        );
        assert_eq!(
            parsed(&["--pro", "a", "--pro", "b"]),
            Parsed::Args(Args {
                prose: Some(vec!["b".to_string()]),
                ..Args::default()
            })
        );
        assert_eq!(
            parsed(&["--selftest", "--resolve"]),
            Parsed::Args(Args {
                selftest: true,
                resolve: true,
                ..Args::default()
            })
        );
        assert_eq!(parsed(&["--bogus", "-h"]), Parsed::Help);
        assert_eq!(parsed(&["-hh"]), Parsed::Help);
        assert_eq!(
            parsed(&["-hx"]),
            error("argument -h/--help: ignored explicit argument 'x'")
        );
    }

    #[test]
    fn help_and_a_usage_error_print_what_argparse_prints() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let help_report = GATE.main(&cx, &["--help".to_string()]);
        assert_eq!((help_report.code, help_report.stdout), (0, help()));
        let refused = GATE.main(&cx, &["--bogus".to_string()]);
        assert_eq!(refused.code, 2);
        assert_eq!(
            refused.stderr,
            format!(
                "{}\n{PROG}: error: unrecognized arguments: --bogus\n",
                usage()
            )
        );
    }
}
