// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `upstream-citation-anchor`: a claim about upstream must still mean something after upstream
//! moves.
//!
//! The gate three callers run, as `scripts/wz-verify.sh upstream_citation_anchor_gate`: the C0
//! form leg and the Layer Z resolution leg of `scripts/run-ci.sh`, and the prose check of
//! `scripts/append-round.sh`. Those legs judge a landing after it is on main (the deferred row of
//! `hook_default_region_gate`). What a commit or an item does to the ratchets of the form arm is
//! asked before that, by `wz-verify change` (`Gate::change`); whether a path and a needle still
//! exist upstream is Layer Z's alone. It is the port of the script of the same
//! name, whose output it gave byte for byte on a tree where the two readers agreed.
//! That script now keeps only the resolver of the pinned checkout and the citation forms its
//! importers use; the rule, the ratchets and every budget are this file's. The functions other gates
//! imported from the script are `pub` here under the same names, so their ports call
//! `crate::gates::upstream_citation_anchor_gate::scan` and the rest the way the Python did.
//!
//! # The rule
//!
//! Upstream moves without this tree, so a line number in a claim about it goes stale silently and
//! then claims something else. A claim is written as an anchor, a backticked upstream path, `@`
//! and a backticked needle, which holds when the path exists at the pin and the needle occurs in
//! that file; a needle that no longer occurs is red. The form is declared, not inferred: a guess at
//! which backtick is load-bearing would grade text nobody wrote as a citation. Where a claim stands
//! on an order, `THEN` and another backticked needle follow the anchor, as often as the order has
//! steps: in the block the anchor's needle opens, each must come after the one before it.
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
//! zenoh-c is cited by its repository's name: an anchor whose path starts `zenoh-c/` claims the
//! file of that path in zenoh-c's checkout at the version `scripts/zenoh-c-oracle.pin` states,
//! which `scripts/install-zenoh-c.sh` provisions. Its axis has the anchored form alone, and it
//! resolves wherever that checkout is found; `--resolve` without it, with an anchor to resolve, is
//! a refusal, and a tree that pins zenoh-c and anchors none of it is one too.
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
//!    root followed by `/`, `.c:`, `.h:` or the zenoh-c root followed by `/`: every form needs one
//!    of them literally, so a text with none yields no match of any form.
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
//! 7. The selftest's own-source checks read this file, not the script, and run on the real tree's
//!    candidates; its fixtures are trees handed in whole and pinned checkouts in a directory of its
//!    own, not git repositories.
//! 8. [`resolved_spans`] gives byte offsets, which a Rust caller indexes a `str` by; the script
//!    gives code-point offsets.
//! 9. `UPSTREAM_VERSION` is read from the tree's `scripts/lib/upstream_feature_census.py` (its
//!    `UPSTREAM_VERSION = "..."` line); the script imports that module, and a module that does not
//!    import is a missing checkout there too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::{Outside, LOCATION};
use wz_corpus::{py, Corpus, SourceFile, Tracer};

use crate::gate::{prog, Context, Found, Gate, Moved, Origin, Reads, Report};
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::jobs::par_map;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "WZ_ZENOH_C_REF",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &[
        "the checkout of vendor/zenoh-pico",
        "the location of the tree",
        "the pinned upstream checkout",
        "the pinned zenoh-c checkout",
        "the prose files --prose names",
        "the selftest's own checkouts",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the checkout of vendor/zenoh-pico",
        "the location of the tree",
        "the selftest's own checkouts",
    ],
};

/// Tracked subtrees and the one file that are not this tree's prose (the script's docstring of
/// `SKIP_PREFIXES` says why each).
pub const SKIP_PREFIXES: [&str; 8] = [
    "vendor/",
    "out/",
    "docs/.atomic/",
    // A round not filed yet: the filing asks its citations by `--prose`, moves the text into the
    // ledger above and deletes the file, so no budget of the tree ever holds it.
    "docs/rounds/pending/",
    // The registers of the C ABI revisions are frozen rows a landing files; the pending record a
    // row is filed from, `docs/abi/pending/`, is prose of the tree and is read.
    "docs/abi/capi-c/",
    "docs/abi/capi-pico/",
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

/// The first segment of a zenoh-c citation's path. zenoh-c is no part of this tree, so its sources
/// are cited by the repository's own name, and the path after it is the path in its checkout.
pub const ZENOH_C_ROOT: &str = "zenoh-c";

/// The file that states the version of zenoh-c the tree is held to, `ZENOH_C_VERSION=<version>`.
pub const ZENOH_C_PIN: &str = "scripts/zenoh-c-oracle.pin";

/// The comment leader an anchor may cross on either side of its `@`.
const LEADER: &str = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)";

/// The literal every zenoh-Rust form needs.
const RS: &[&str] = &[".rs"];
/// The literal every pico form needs: the root and its separator.
const PICO: &[&str] = &["vendor/zenoh-pico/"];
/// The literal every zenoh-c form needs: the root and its separator.
const ZENOH_C: &[&str] = &["zenoh-c/"];
/// The literals the basename form needs.
const BASENAME: &[&str] = &[".rs:", ".c:", ".h:"];

/// Whether a text holds a literal some form needs (see the module doc, point 1).
static RELEVANT: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"\.rs|vendor/zenoh-pico/|\.[ch]:|zenoh-c/").expect("a fixed pattern")
});

/// `_PATH`: an upstream zenoh source path, root-anchored.
fn path_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", UPSTREAM_ROOTS.join("|"))
}

/// `_ROOTLESS_PATH`.
fn rootless_pattern() -> String {
    format!(r"(?:{})/[\w/.-]+\.rs", ROOTLESS_SEGMENTS.join("|"))
}

/// `_PICO_PATH` without its trailing look-ahead, which [`Form`] checks. A CMake file is cited
/// too: a default of a pico build is stated in one, not in a source.
fn pico_path_pattern() -> String {
    format!(r"{}/[\w/.-]+\.(?:c|h|h\.in|cmake)", pyre::escape(PICO_ROOT))
}

/// A zenoh-c source path: Rust, C, a header, a manifest or a build file of its checkout.
fn zenoh_c_path_pattern() -> String {
    format!(
        r"{}/[\w/.-]+\.(?:rs|h|c|in|toml|txt|cmake)",
        pyre::escape(ZENOH_C_ROOT)
    )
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

/// What may follow an anchor, once or more: `` THEN \`needle\` ``, which says that in the block the
/// anchor's needle opens, this one comes after the one before it.
static THEN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(&format!(r"^{LEADER}THEN{LEADER}`([^`\n]{{1,200}})`"))
        .expect("a pattern of this file")
});

/// The needles the THENs at the head of `text` name, in order.
fn then_needles(mut text: &str) -> Vec<&str> {
    let mut needles = Vec::new();
    while let Some(found) = THEN.captures(text) {
        let (Some(whole), Some(needle)) = (found.get(0), found.get(1)) else {
            break;
        };
        needles.push(needle.as_str());
        text = &text[whole.end()..];
    }
    needles
}

/// The first of `needles` that is out of its order in the block `opener` opens in `source`: the
/// lines from the one that holds it to the brace that closes at that line's indentation. Each is
/// looked for where it first occurs in the block, so a second occurrence further down cannot stand
/// in for the order of the first.
fn out_of_order<'a>(source: &str, opener: &str, needles: &[&'a str]) -> Option<&'a str> {
    let first = *needles.first()?;
    let Some(at) = source.find(opener) else {
        return Some(first);
    };
    let line = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = source[line..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let body = &source[at + opener.len()..];
    let block = body
        .find(&format!("\n{indent}}}"))
        .map_or(body, |end| &body[..end]);
    let mut last = None;
    for needle in needles {
        let found = block.find(needle);
        if found.is_none() || found <= last {
            return Some(needle);
        }
        last = found;
    }
    None
}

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

/// `ZENOH_C_ANCHOR_CITE`: a zenoh-c path and a needle. The only form of the zenoh-c axis: a line
/// or a bare path of zenoh-c is in no bucket and claims nothing this gate resolves.
pub static ZENOH_C_ANCHOR_CITE: LazyLock<Form> = LazyLock::new(|| {
    Form::new(
        &format!(
            r"`({})`{LEADER}@{LEADER}`([^`\n]{{1,200}})`",
            zenoh_c_path_pattern()
        ),
        2,
        false,
        ZENOH_C,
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

/// The pinned upstream checkout, and the places it is looked for: on the machine, in no tree.
pub const UPSTREAM: &str = "the pinned upstream checkout";
/// The submodule's checkout the pico axis resolves against, named as [`wz_corpus::Corpus::submodule`]
/// names the checkout it reads.
pub const PICO_CHECKOUT: &str = "the checkout of vendor/zenoh-pico";
/// The prose files `--prose` names, read from the disk.
const PROSE: &str = "the prose files --prose names";
/// The checkouts a selftest writes in a directory of its own.
pub const FIXTURES: &str = "the selftest's own checkouts";

/// A text as `read_text(errors="replace")` gives it: lossy UTF-8, universal newlines.
fn read_text(up: Outside<'_>, path: &Path) -> Option<String> {
    up.read(path)
        .ok()
        .map(|bytes| py::universal_newlines(&py::decode_replace(&bytes)))
}

fn is_file(up: Outside<'_>, path: &Path) -> bool {
    up.metadata(path).is_ok_and(|m| m.is_file())
}

fn is_dir(up: Outside<'_>, path: &Path) -> bool {
    up.metadata(path).is_ok_and(|m| m.is_dir())
}

fn lexists(up: Outside<'_>, path: &Path) -> bool {
    up.symlink_metadata(path).is_ok()
}

/// A pinned upstream checkout: walked once for the directories `glob("**/...")` visits, each
/// file read at most once.
pub struct Pin {
    root: PathBuf,
    shown: String,
    dirs: OnceLock<Vec<String>>,
    texts: Mutex<HashMap<String, Arc<str>>>,
    /// What records each read of the checkout, an answer held from an earlier read included.
    tracer: Tracer,
    /// The name the reads are recorded under.
    what: &'static str,
}

impl Pin {
    /// The checkout at `path`, shown as `str(Path(path))`, its reads recorded by `tracer` as
    /// reads of `what`.
    pub fn at(path: &str, tracer: &Tracer, what: &'static str) -> Pin {
        let shown = pathlib_str(path);
        Pin {
            root: PathBuf::from(&shown),
            shown,
            dirs: OnceLock::new(),
            texts: Mutex::new(HashMap::new()),
            tracer: tracer.clone(),
            what,
        }
    }

    fn reader(&self) -> Outside<'_> {
        self.tracer.outside(self.what)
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
        is_file(self.reader(), &self.path(rel))
    }

    /// `(ref / rel).is_dir()`.
    pub fn is_dir(&self, rel: &str) -> bool {
        is_dir(self.reader(), &self.path(rel))
    }

    /// The checkout's files, read once per process ([`wz_corpus::Corpus::external`]); each run
    /// that asks records the read.
    pub fn tree(&self) -> Result<Arc<wz_corpus::Corpus>, String> {
        self.reader().tree(&self.root).map_err(|e| e.to_string())
    }

    /// `(ref / rel).read_text(errors="replace")`.
    pub fn text(&self, rel: &str) -> Arc<str> {
        let key = parts(rel).join("/");
        let up = self.reader();
        let mut texts = self.texts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(text) = texts.get(&key) {
            up.note();
            return Arc::clone(text);
        }
        let text: Arc<str> = read_text(up, &self.path(&key)).unwrap_or_default().into();
        texts.insert(key, Arc::clone(&text));
        text
    }

    /// The number of lines `str.splitlines` finds in the file.
    pub fn nlines(&self, rel: &str) -> usize {
        py::splitlines(&self.text(rel)).len()
    }

    /// The directories `glob("**/...")` starts from, relative ("" for the root), in its order.
    fn dirs(&self) -> &[String] {
        let up = self.reader();
        up.note();
        self.dirs.get_or_init(|| {
            let mut out = vec![String::new()];
            if is_dir(up, &self.root) {
                walk(up, &self.root, "", &mut out);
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
        let up = self.reader();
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
                    if !lexists(up, &at) || (!last && !is_dir(up, &at)) {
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
        let up = self.reader();
        let Ok(entries) = up.read_dir(&self.root) else {
            return BTreeSet::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| is_dir(up, &entry.path()))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with('.'))
            .collect()
    }
}

/// `Path.walk(follow_symlinks=False)` as `glob("**")` takes it: each directory's subdirectories,
/// in the order the directory lists them, when the walk reaches it, depth first.
fn walk(up: Outside<'_>, root: &Path, rel: &str, out: &mut Vec<String>) {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(entries) = up.read_dir(dir) else {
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
        walk(up, root, kid, out);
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
    /// The line the citation begins on, where the scan that found it reads lines.
    pub line: Option<usize>,
}

impl Finding {
    fn new(where_: &str, detail: String) -> Finding {
        Finding {
            where_: where_.to_string(),
            detail,
            line: None,
        }
    }

    fn at(where_: &str, line: usize, detail: String) -> Finding {
        Finding {
            line: Some(line),
            ..Finding::new(where_, detail)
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
    for scanned in per_file {
        counts.add(&scanned.counts);
        findings.extend(scanned.findings);
    }
    (counts, findings)
}

/// What `scan_file` reads of one file.
struct Scanned {
    counts: Counts,
    findings: Vec<Finding>,
    /// Each citation with no anchor, as it is written, and the line it begins on.
    unanchored: Vec<(usize, String)>,
}

/// The line of `text` that the byte `at` of `blanked` is on: `blanked` is `text` with spans
/// blanked (`blank_spans`), which keeps the number of its characters and not of its bytes or lines.
fn line_at(text: &str, blanked: &str, at: usize) -> usize {
    let before = blanked[..at].chars().count();
    1 + text.chars().take(before).filter(|c| *c == '\n').count()
}

fn scan_file(
    rel: &str,
    text: &str,
    pin: Option<&Pin>,
    rootless_loc: Option<&RootlessLoc>,
) -> Scanned {
    let whole = text;
    let mut counts = Counts::default();
    let mut findings = Vec::new();
    let mut unanchored = Vec::new();
    let resolving = pin.zip(rootless_loc);

    let gone = GONE_CITE.finditer(text);
    for m in &gone {
        let line = || line_at(whole, text, m.start);
        counts.gone += 1;
        let path = m.g(1);
        let Some((pin, _)) = resolving else {
            continue;
        };
        if let Some(hit) = pin.glob(path).first() {
            findings.push(Finding::at(
                rel,
                line(),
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
        let line = || line_at(whole, &text, m.start);
        counts.absent += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some((pin, _)) = resolving else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line(),
                format!(
                    "`{path}` is marked @ ABSENT, but the pin has no such file at all. That claim \
                     is about a path which is GONE, and the marker for it is @ REMOVED -- this one \
                     asserts that a file WHICH EXISTS no longer carries a needle"
                ),
            ));
        } else if pin.text(path).contains(needle) {
            findings.push(Finding::at(
                rel,
                line(),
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
        let line = || line_at(whole, &text, m.start);
        counts.anchored += 1;
        let (path, needle) = (m.g(1), m.g(2));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line(),
                format!("anchor cites `{path}`, which does not exist at the pin"),
            ));
        } else if !pin.text(path).contains(needle) {
            findings.push(Finding::at(
                rel,
                line(),
                format!("anchor `{needle}` does not occur in `{path}` at the pin"),
            ));
        } else if let Some(late) =
            out_of_order(&pin.text(path), needle, &then_needles(&text[m.end..]))
        {
            findings.push(Finding::new(
                rel,
                format!(
                    "`{late}` does not come in the order the sentence says in the block \
                     `{needle}` opens in `{path}` at the pin: upstream moved it, so what stands on \
                     the order is to be read again"
                ),
            ));
        }
    }
    let rest = blank_spans(&text, &anchored);

    for m in LINE_CITE.finditer(&rest) {
        let line = line_at(whole, &rest, m.start);
        counts.line += 1;
        let (path, n) = (m.g(1), PyInt::parse(m.g(2)));
        unanchored.push((line, format!("{path}:{n}")));
        let Some(pin) = pin else {
            continue;
        };
        if !pin.is_file(path) {
            findings.push(Finding::at(
                rel,
                line,
                format!("`{path}:{n}` names a file that is gone at the pin"),
            ));
        } else if n.exceeds(pin.nlines(path)) {
            findings.push(Finding::at(
                rel,
                line,
                format!(
                    "`{path}:{n}` is past the end of that file ({} lines) at the pin",
                    pin.nlines(path)
                ),
            ));
        }
    }
    for m in ROOTLESS_LINE_CITE.finditer(&rest) {
        let line = line_at(whole, &rest, m.start);
        counts.rootless_line += 1;
        let n = PyInt::parse(m.g(2));
        unanchored.push((line, format!("{}:{n}", m.g(1))));
        let (got, stale) = rootless_finding(rel, line, m.g(1), Some(&n), resolving);
        findings.extend(got);
        counts.rootless_stale_line += stale;
    }
    let without_lines = ROOTLESS_LINE_CITE.blank(&LINE_CITE.blank(&rest));
    for m in BARE_CITE.finditer(&without_lines) {
        let line = line_at(whole, &without_lines, m.start);
        counts.bare += 1;
        let path = m.g(1);
        unanchored.push((line, path.to_string()));
        if pin.is_some_and(|pin| !pin.is_file(path)) {
            findings.push(Finding::at(
                rel,
                line,
                format!("`{path}` names a file that is gone at the pin"),
            ));
        }
    }
    for m in ROOTLESS_BARE_CITE.finditer(&without_lines) {
        let line = line_at(whole, &without_lines, m.start);
        counts.rootless_bare += 1;
        unanchored.push((line, m.g(1).to_string()));
        let (got, _) = rootless_finding(rel, line, m.g(1), None, resolving);
        findings.extend(got);
    }
    Scanned {
        counts,
        findings,
        unanchored,
    }
}

/// `_rootless_finding`: resolve one root-less citation; its findings and whether its line is
/// stale (1) or not (0).
fn rootless_finding(
    rel: &str,
    line: usize,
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
            vec![Finding::at(
                rel,
                line,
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
                vec![Finding::at(
                    rel,
                    line,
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
            vec![Finding::at(
                rel,
                line,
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
    /// What records each read of the checkout ([`PICO_CHECKOUT`]).
    pub tracer: Tracer,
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
            tracer: Tracer::default(),
            recorded: false,
            why: format!("this tree records no {PICO_ROOT} submodule"),
        }
    }
}

/// `pico_checkout`: the submodule checkout the pico axis resolves against, used only at the
/// commit the index records for it.
pub fn pico_checkout(cx: &Context) -> Result<PicoCheckout, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let Some(recorded) = corpus.gitlinks().get(PICO_ROOT).cloned() else {
        return Ok(PicoCheckout::unrecorded());
    };
    let tracer = cx.tracer();
    let checkout = tracer.outside(PICO_CHECKOUT);
    let sub = cx.root().join(PICO_ROOT);
    let none = |why: String| PicoCheckout {
        dir: None,
        tracer: tracer.clone(),
        recorded: true,
        why,
    };
    if !checkout.exists(sub.join(".git")) {
        return Ok(none(format!("{PICO_ROOT} is not checked out here")));
    }
    let Ok(head) = checkout.git_line(&sub, &["rev-parse", "HEAD"]) else {
        return Ok(none(format!("{PICO_ROOT} has no readable HEAD")));
    };
    if head != recorded {
        let short = |s: &str| s.chars().take(10).collect::<String>();
        return Ok(none(format!(
            "{PICO_ROOT} is checked out at {} and this tree records {}",
            short(&head),
            short(&recorded)
        )));
    }
    Ok(PicoCheckout {
        dir: Some(sub),
        tracer: tracer.clone(),
        recorded: true,
        why: String::new(),
    })
}

/// A checkout's sources as an axis reads them, each once: a cited path is `root`, `/` and the
/// path in the checkout.
struct CheckoutSource<'a> {
    dir: Option<CheckoutDir<'a>>,
    root: &'static str,
    cache: Mutex<HashMap<String, Option<Arc<str>>>>,
}

impl CheckoutSource<'_> {
    fn get(&self, path: &str) -> Option<Arc<str>> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(found) = cache.get(path) {
            return found.clone();
        }
        let found = self.dir.and_then(|CheckoutDir { dir, reader }| {
            let tail: String = path.chars().skip(self.root.chars().count() + 1).collect();
            let file = dir.join(tail);
            if is_file(reader, &file) {
                read_text(reader, &file).map(Arc::from)
            } else {
                None
            }
        });
        cache.insert(path.to_string(), found.clone());
        found
    }
}

/// A checkout an axis resolves against (the pico submodule, the zenoh-c checkout) and the reader
/// its reads are recorded by.
#[derive(Clone, Copy)]
pub struct CheckoutDir<'a> {
    pub dir: &'a Path,
    pub reader: Outside<'a>,
}

/// `scan_pico`: the pico axis, every occurrence in one of three buckets and, when `pico_dir` is
/// the submodule's checkout, a finding for each citation it does not support.
pub fn scan_pico(files: &[Cited], pico_dir: Option<CheckoutDir<'_>>) -> (PicoCounts, Vec<Finding>) {
    let source = CheckoutSource {
        dir: pico_dir,
        root: PICO_ROOT,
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

/// The zenoh-c checkout the tree's `ZENOH_C_PIN` names, and the places it is looked for.
pub const ZENOH_C_CHECKOUT: &str = "the pinned zenoh-c checkout";

/// What the zenoh-c axis can resolve against in one tree.
#[derive(Clone, Debug)]
pub struct ZenohCCheckout {
    /// The checkout, when its manifest declares the pinned version.
    pub dir: Option<PathBuf>,
    /// What records each read of the checkout ([`ZENOH_C_CHECKOUT`]).
    pub tracer: Tracer,
    /// Whether the tree pins a version of zenoh-c at all.
    pub pinned: bool,
    /// Why there is no checkout to resolve against.
    pub why: String,
}

impl ZenohCCheckout {
    /// A tree that pins no zenoh-c.
    pub fn unpinned() -> ZenohCCheckout {
        ZenohCCheckout {
            dir: None,
            tracer: Tracer::default(),
            pinned: false,
            why: format!("this tree has no {ZENOH_C_PIN}"),
        }
    }
}

/// The version `ZENOH_C_PIN` states: the value of its `ZENOH_C_VERSION=` line.
pub fn zenoh_c_pinned_version(pin: &str) -> Option<String> {
    pin.lines()
        .find_map(|line| line.strip_prefix("ZENOH_C_VERSION="))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

/// The version a manifest's first `version = "<v>"` line states: zenoh-c's package version, which
/// its manifest states before any dependency's.
fn manifest_version(manifest: &str) -> Option<&str> {
    manifest.lines().find_map(|line| {
        let value = line
            .strip_prefix("version")?
            .trim_start()
            .strip_prefix('=')?;
        value.trim().strip_prefix('"')?.split('"').next()
    })
}

/// Where the zenoh-c checkout is looked for, as `zenoh_c_archive_arm.oracle_source` and
/// `scripts/install-zenoh-c.sh` place it: `WZ_ZENOH_C_REF`, else `target/zenoh-c-ref` under the
/// artifact root. An error is the `ValueError` of a relative `WZ_ARTIFACT_ROOT`.
fn zenoh_c_location(tracer: &Tracer, checkout: &Path) -> Result<PathBuf, String> {
    if let Some(named) = env(tracer, "WZ_ZENOH_C_REF").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(named));
    }
    let root = match env(tracer, "WZ_ARTIFACT_ROOT").filter(|v| !v.is_empty()) {
        None => checkout.to_path_buf(),
        Some(value) if value.starts_with('/') => PathBuf::from(py::normpath(&value)),
        Some(value) => {
            return Err(format!(
                "ValueError: WZ_ARTIFACT_ROOT must be an absolute path, got {}",
                py::py_repr_str(&value)
            ))
        }
    };
    Ok(root.join("target").join("zenoh-c-ref"))
}

/// `zenoh_c_checkout`: the zenoh-c checkout the zenoh-c axis resolves against, used only when its
/// manifest declares the version the tree pins.
pub fn zenoh_c_checkout(cx: &Context) -> Result<ZenohCCheckout, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let Some(pin) = corpus.text(ZENOH_C_PIN).map_err(|e| e.to_string())? else {
        return Ok(ZenohCCheckout::unpinned());
    };
    let tracer = cx.tracer();
    let none = |why: String| ZenohCCheckout {
        dir: None,
        tracer: tracer.clone(),
        pinned: true,
        why,
    };
    let Some(version) = zenoh_c_pinned_version(pin) else {
        return Ok(none(format!("{ZENOH_C_PIN} states no ZENOH_C_VERSION")));
    };
    let dir = zenoh_c_location(tracer, cx.root())?;
    let up = tracer.outside(ZENOH_C_CHECKOUT);
    let Some(manifest) = read_text(up, &dir.join("Cargo.toml")) else {
        return Ok(none(format!(
            "no zenoh-c checkout at {} (`bash scripts/install-zenoh-c.sh` provisions it)",
            dir.display()
        )));
    };
    match manifest_version(&manifest) {
        Some(found) if found == version => Ok(ZenohCCheckout {
            dir: Some(dir),
            tracer: tracer.clone(),
            pinned: true,
            why: String::new(),
        }),
        found => Ok(none(format!(
            "the zenoh-c checkout at {} is at {} and {ZENOH_C_PIN} pins {version}",
            dir.display(),
            found.unwrap_or("no version")
        ))),
    }
}

/// `scan_zenoh_c`: the anchored citations of zenoh-c, counted and, when `dir` is the checkout at
/// the pin, a finding for each whose file the checkout lacks or whose needle that file lacks.
pub fn scan_zenoh_c(files: &[Cited], dir: Option<CheckoutDir<'_>>) -> (usize, Vec<Finding>) {
    let source = CheckoutSource {
        dir,
        root: ZENOH_C_ROOT,
        cache: Mutex::new(HashMap::new()),
    };
    let per_file = par_map(files, |file| {
        let anchors = ZENOH_C_ANCHOR_CITE.finditer(&file.text);
        let mut findings = Vec::new();
        if dir.is_some() {
            for m in &anchors {
                match source.get(m.g(1)) {
                    None => findings.push(Finding::new(
                        &file.rel,
                        format!(
                            "anchor cites `{}`, which the zenoh-c checkout does not have",
                            m.g(1)
                        ),
                    )),
                    Some(body) if !body.contains(m.g(2)) => findings.push(Finding::new(
                        &file.rel,
                        format!(
                            "anchor `{}` does not occur in `{}` at the pinned zenoh-c",
                            m.g(2),
                            m.g(1)
                        ),
                    )),
                    Some(_) => {}
                }
            }
        }
        (anchors.len(), findings)
    });
    let mut anchored = 0;
    let mut findings = Vec::new();
    for (n, f) in per_file {
        anchored += n;
        findings.extend(f);
    }
    (anchored, findings)
}

/// `zenoh_c_verdict`: the refusals of the zenoh-c axis. A tree that pins zenoh-c and cites none of
/// it anchored has a pattern that stopped matching; `resolve` with an anchor and no checkout at
/// the pin is a resolution that did not happen, which must not pass as one that did.
pub fn zenoh_c_verdict(
    anchored: usize,
    findings: &[Finding],
    checkout: &ZenohCCheckout,
    resolve: bool,
) -> Vec<String> {
    let mut refusals = Vec::new();
    if checkout.pinned && anchored == 0 {
        refusals.push(format!(
            "this tree pins zenoh-c ({ZENOH_C_PIN}) and the zenoh-c axis found ZERO anchored \
             citations of it -- the pattern stopped matching, which a green run would hide"
        ));
    }
    if resolve && anchored > 0 && checkout.dir.is_none() {
        refusals.push(format!(
            "--resolve asks each of the {anchored} zenoh-c anchor(s) to resolve, and there is no \
             checkout to resolve them against: {}",
            checkout.why
        ));
    }
    refusals.extend(
        findings
            .iter()
            .map(|f| format!("{}: {}", f.where_, f.detail)),
    );
    refusals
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
                lexists(pin.reader(), &at) && is_dir(pin.reader(), &at)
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
const RESIDUE_ROWS: [(&str, usize); 27] = [
    ("auth", 4),
    ("codec", 3),
    ("dispatcher", 44),
    ("establishment", 31),
    ("ext", 13),
    ("lowlatency", 2),
    ("memory_backend", 11),
    ("protocol", 7),
    ("routing", 1),
    ("runtime", 1),
    ("storages_mgt", 23),
    ("unicast", 67),
    ("universal", 5),
    ("zenoh-backend-traits", 8),
    ("zenoh-codec", 40),
    ("zenoh-config", 12),
    ("zenoh-link", 1),
    ("zenoh-link-commons", 4),
    ("zenoh-link-tcp", 2),
    ("zenoh-link-tls", 5),
    ("zenoh-link-udp", 5),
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
            line: 246,
            bare: 43,
            rootless_line: 74,
            rootless_bare: 17,
            rootless_stale_line: 0,
            residue: RESIDUE_ROWS
                .iter()
                .map(|(seg, n)| (seg.to_string(), *n))
                .collect(),
            rootless_total: 429,
            pico_line: 272,
            pico_bare: 114,
            basename_line: 959,
        }
    }

    /// `rootless_undeclared_budget`: the residue budget as one figure.
    pub fn undeclared(&self) -> usize {
        self.residue.values().sum()
    }
}

/// The budgets `text`, this file as some tree has it, states: what [`Budgets::tree`] is in a build
/// of it. None where it states none in this form.
fn stated(text: &str) -> Option<Budgets> {
    let part = |from: &str, to: &str| Some(text.split_once(from)?.1.split_once(to)?.0);
    let figures = part("pub fn tree() -> Budgets {\n", "\n    }\n")?;
    let figure = |name: &str| {
        figures.lines().find_map(|line| {
            let rest = line.trim().strip_prefix(name)?.strip_prefix(": ")?;
            rest.strip_suffix(',')?.parse().ok()
        })
    };
    let row = |line: &str| {
        let row = line.trim().strip_prefix("(\"")?.strip_suffix("),")?;
        let (seg, n) = row.split_once("\", ")?;
        Some((seg.to_string(), n.parse().ok()?))
    };
    Some(Budgets {
        line: figure("line")?,
        bare: figure("bare")?,
        rootless_line: figure("rootless_line")?,
        rootless_bare: figure("rootless_bare")?,
        rootless_stale_line: figure("rootless_stale_line")?,
        residue: part("const RESIDUE_ROWS: ", "\n];\n")?
            .lines()
            .skip(1)
            .map(row)
            .collect::<Option<_>>()?,
        rootless_total: figure("rootless_total")?,
        pico_line: figure("pico_line")?,
        pico_bare: figure("pico_bare")?,
        basename_line: figure("basename_line")?,
    })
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
    pub zenoh_c: ZenohCCheckout,
    /// `scripts/run-ci.sh`, when the tree has it.
    pub runci: Option<String>,
}

/// `git ls-files` of the tree `corpus` holds, split on whitespace as the script splits it: the index's
/// paths, gitlinks among them, in its order.
fn listing(corpus: &Corpus) -> Vec<String> {
    corpus
        .entries()
        .keys()
        .flat_map(|path| py::split_ws(path))
        .map(String::from)
        .collect()
}

/// Whether `path` is in a subtree that is not this tree's prose.
fn skipped(path: &str) -> bool {
    SKIP_PREFIXES.iter().any(|skip| path.starts_with(skip))
}

/// The paths of a listing outside the skipped subtrees.
fn unskipped(listed: Vec<String>) -> Vec<String> {
    listed.into_iter().filter(|f| !skipped(f)).collect()
}

/// `tracked_files`: the tracked paths of the tree at `cx`, the skipped subtrees left out.
pub fn tracked_files(cx: &Context) -> Result<Vec<String>, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    Ok(unskipped(listing(corpus)))
}

impl Tree {
    /// The work tree of `cx`, each file read once through its corpus.
    pub fn of_work_tree(cx: &Context) -> Result<Tree, String> {
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        Ok(Tree::of_corpus(
            corpus,
            pico_checkout(cx)?,
            zenoh_c_checkout(cx)?,
        ))
    }

    /// The tree `corpus` holds, its pico axis resolved against `pico` and its zenoh-c axis
    /// against `zenoh_c`.
    fn of_corpus(corpus: &Corpus, pico: PicoCheckout, zenoh_c: ZenohCCheckout) -> Tree {
        let listed = listing(corpus);
        let names = listed
            .iter()
            .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
            .collect();
        let files = unskipped(listed);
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
        Tree {
            files,
            cited,
            names,
            pico,
            zenoh_c,
            runci,
        }
    }

    /// A tree of the files handed in, tracked in path order, with `runci` beside them untracked,
    /// no submodule and no zenoh-c pin.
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
            zenoh_c: ZenohCCheckout::unpinned(),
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

pub(crate) fn env(tracer: &Tracer, name: &str) -> Option<String> {
    tracer
        .var_os(name)
        .map(|v| v.to_string_lossy().into_owned())
}

/// `os.path.expanduser` of `~` and `~/...` from `HOME`.
pub(crate) fn expanduser(tracer: &Tracer, path: &str) -> String {
    let Some(rest) = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    else {
        return path.to_string();
    };
    match env(tracer, "HOME") {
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
fn home_raw(tracer: &Tracer) -> String {
    pathlib_str(&env(tracer, "HOME").unwrap_or_else(|| "~".to_string()))
}

/// The directories under `dir` that `glob` lists for a wildcard: not hidden, a directory
/// (following a link), named as `keep` accepts; in the directory's order.
fn glob_dirs(up: Outside<'_>, dir: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(entries) = up.read_dir(if dir.is_empty() { "." } else { dir }) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| is_dir(up, &entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.') && keep(name))
        .collect()
}

/// The places the pinned zenoh manifest is looked for (`upstream_feature_census.upstream_anchors`,
/// its manifests), in order; an error is the `ValueError` of a relative `WZ_ARTIFACT_ROOT`.
fn manifest_candidates(
    tracer: &Tracer,
    checkout: &Path,
    version: &str,
) -> Result<Vec<String>, String> {
    let up = tracer.outside(UPSTREAM);
    let env = |name: &str| env(tracer, name);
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
                .unwrap_or_else(|| join_path(&home_raw(tracer), ".cache"));
            join_path(
                &pathlib_str(&expanduser(tracer, &pathlib_str(&cache))),
                "watching-zenoh/oracles",
            )
        }
    };
    out.push(join_path(
        &store,
        &format!("zenohd/{version}/src/zenoh/Cargo.toml"),
    ));
    let home = pathlib_str(&expanduser(tracer, &home_raw(tracer)));
    let checkouts = join_path(&home, ".cargo/git/checkouts");
    let mut found = Vec::new();
    for repo in glob_dirs(up, &checkouts, |name| name.starts_with("zenoh-")) {
        let repo = join_path(&checkouts, &repo);
        for rev in glob_dirs(up, &repo, |_| true) {
            let crate_dir = join_path(&repo, &format!("{rev}/zenoh"));
            if is_dir(up, Path::new(&crate_dir))
                && lexists(up, &Path::new(&crate_dir).join("Cargo.toml"))
            {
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
    for index in glob_dirs(up, &registry, |_| true) {
        let crate_dir = join_path(&registry, &format!("{index}/zenoh-{version}"));
        if is_dir(up, Path::new(&crate_dir))
            && lexists(up, &Path::new(&crate_dir).join("Cargo.toml"))
        {
            found.push(format!("{crate_dir}/Cargo.toml"));
        }
    }
    found.sort();
    out.extend(found);
    Ok(out)
}

/// `checkout_at_pin`: whether the checkout at `root` declares version `want` (the `zenoh`
/// crate's manifest, else the workspace's).
pub fn checkout_at_pin(up: Outside<'_>, root: &str, want: &str) -> bool {
    static VERSION: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"^version\s*=\s*"([^"]+)""#, pyre::M));
    let root = Path::new(root);
    for manifest in [
        root.join("zenoh").join("Cargo.toml"),
        root.join("Cargo.toml"),
    ] {
        if !is_file(up, &manifest) {
            continue;
        }
        let text = read_text(up, &manifest).unwrap_or_default();
        if VERSION.search(&text).is_some_and(|m| m.g(1) == want) {
            return true;
        }
    }
    false
}

/// `upstream_root`: the first candidate checkout that holds the protocol crate and declares the
/// pinned version; none when none does.
pub fn upstream_root(
    tracer: &Tracer,
    checkout: &Path,
    version: &str,
) -> Result<Option<Pin>, String> {
    let up = tracer.outside(UPSTREAM);
    for manifest in manifest_candidates(tracer, checkout, version)? {
        if !is_file(up, Path::new(&manifest)) {
            continue;
        }
        let root = pathlib_parent(&pathlib_parent(&manifest));
        let protocol = Path::new(&root)
            .join("commons")
            .join("zenoh-protocol")
            .join("src")
            .join("lib.rs");
        if !is_file(up, &protocol) {
            continue;
        }
        if checkout_at_pin(up, &root, version) {
            return Ok(Some(Pin::at(&root, tracer, UPSTREAM)));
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
    let checkout = cx
        .tracer()
        .outside(LOCATION)
        .canonicalize(cx.root())
        .unwrap_or_else(|_| cx.root().to_path_buf());
    match upstream_version(cx) {
        Some(version) => upstream_root(cx.tracer(), &checkout, &version),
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

    let pico_dir = tree.pico.dir.as_deref().map(|dir| CheckoutDir {
        dir,
        reader: tree.pico.tracer.outside(PICO_CHECKOUT),
    });
    let (pico_counts, pico_findings) = scan_pico(&tree.cited, pico_dir);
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
    let zenoh_c_dir = tree.zenoh_c.dir.as_deref().map(|dir| CheckoutDir {
        dir,
        reader: tree.zenoh_c.tracer.outside(ZENOH_C_CHECKOUT),
    });
    let (zenoh_c_anchored, zenoh_c_findings) = scan_zenoh_c(&tree.cited, zenoh_c_dir);
    let zenoh_c_resolved = match &tree.zenoh_c.dir {
        Some(_) => "resolved against the zenoh-c checkout at the pinned version".to_string(),
        None => format!("FORM only: {}", tree.zenoh_c.why),
    };
    report.out(format!(
        "  upstream-citation-anchor: zenoh-c axis -- {zenoh_c_anchored} anchored citation(s) of \
         {ZENOH_C_ROOT}; {zenoh_c_resolved}."
    ));
    for line in zenoh_c_verdict(zenoh_c_anchored, &zenoh_c_findings, &tree.zenoh_c, resolve) {
        report.err(format!("  upstream-citation-anchor: FAIL -- {line}"));
        failed = true;
    }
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
             and basename ratchets too, and every zenoh-c anchor resolves against its pinned \
             checkout.",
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

/// This file, which holds the budgets.
const SOURCE: &str = "tools/wz-verify/wz-verify/src/gates/upstream_citation_anchor_gate.rs";

/// What holds the form arm's deferral to a lane ([`resolution_arm_is_wired`]).
const RUNCI: &str = "scripts/run-ci.sh";

/// The directory names of `path`.
fn directories(path: &str) -> Vec<&str> {
    let mut comps = parts(path);
    comps.pop();
    comps
}

/// Whether a basename citation can name the file at `path`.
fn nameable(path: &str) -> bool {
    [".rs", ".c", ".h"].contains(&suffix(path))
}

/// Every occurrence of every form in `text`, in its order.
fn occurrences(text: &str) -> String {
    let mut hits: Vec<Hit> = resolved_forms()
        .into_iter()
        .chain([
            &*ANY_TOKEN,
            &*PICO_ANCHOR_CITE,
            &*PICO_LINE_CITE,
            &*PICO_BARE_CITE,
            &*ZENOH_C_ANCHOR_CITE,
            &*BASENAME_LINE_CITE,
        ])
        .flat_map(|form| form.finditer(text))
        .collect();
    hits.sort_by_key(|hit| (hit.start, hit.end));
    hits.iter()
        .map(|hit| hit.g(0))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The budgets of the tree `corpus` holds, which a parent of a change has of its own; `built`, those
/// of this build, where it states none.
fn budgets_of(corpus: &Corpus, built: &Budgets) -> Result<Budgets, String> {
    let text = corpus.text(SOURCE).map_err(|e| e.to_string())?;
    Ok(text.and_then(stated).unwrap_or_else(|| built.clone()))
}

/// What of the paths `moved` the form arm's counts depend on, as `corpus` has it: the same here and
/// in a parent, the counts did not move. Nothing but the moved files is read.
fn screen(
    corpus: &Corpus,
    moved: &BTreeSet<String>,
    built: &Budgets,
) -> Result<Vec<Found>, String> {
    let listed = listing(corpus);
    let names: HashSet<String> = listed
        .iter()
        .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
        .collect();
    let dirs = own_directory_names(&unskipped(listed));
    let mut said = BTreeSet::new();
    for path in moved {
        if nameable(path) {
            let name = path.rsplit('/').next().unwrap_or(path);
            said.insert(format!("{name} is tracked: {}", names.contains(name)));
        }
        if skipped(path) {
            continue;
        }
        for dir in directories(path) {
            said.insert(format!("{dir}/ is tracked: {}", dirs.contains(dir)));
        }
        let cited = match corpus.read(path).map_err(|e| e.to_string())? {
            Some(bytes) => Cited::of_bytes(path, bytes),
            None => None,
        };
        let cites = cited
            .map(|file| occurrences(&file.text))
            .unwrap_or_default();
        said.insert(format!("{path} cites:\n{cites}"));
    }
    if moved.contains(SOURCE) {
        let budgets = budgeted(&budgets_of(corpus, built)?);
        said.insert(format!("the budgets are {budgets:?}"));
    }
    if moved.contains(RUNCI) {
        let text = corpus.text(RUNCI).map_err(|e| e.to_string())?;
        let wired = resolution_arm_is_wired(text.map(py::universal_newlines).as_deref());
        said.insert(format!("the resolution arm is wired: {wired}"));
    }
    Ok(said
        .into_iter()
        .map(|key| Found {
            text: key.clone(),
            key,
        })
        .collect())
}

/// The ratchets of the form arm, each with its count over `files`.
fn tallies(
    files: &[Cited],
    names: &HashSet<String>,
    candidates: &BTreeSet<String>,
) -> BTreeMap<String, usize> {
    let (counts, _) = scan(files, None, None);
    let (pico, _) = scan_pico(files, None);
    let residue: BTreeMap<String, usize> = first_segment_occurrences(files)
        .into_iter()
        .filter(|(seg, _)| candidates.contains(seg))
        .collect();
    ratchets(
        [
            counts.line,
            counts.bare,
            counts.rootless_line,
            counts.rootless_bare,
        ],
        [pico.line, pico.bare, scan_basenames(files, names)],
        &residue,
        counts.rootless_line + counts.rootless_bare + residue.values().sum::<usize>(),
    )
}

/// The budget of each ratchet [`tallies`] counts.
fn budgeted(budgets: &Budgets) -> BTreeMap<String, usize> {
    ratchets(
        [
            budgets.line,
            budgets.bare,
            budgets.rootless_line,
            budgets.rootless_bare,
        ],
        [budgets.pico_line, budgets.pico_bare, budgets.basename_line],
        &budgets.residue,
        budgets.rootless_total,
    )
}

/// The figures of the form arm's ratchets under their names.
fn ratchets(
    [line, bare, rootless_line, rootless_bare]: [usize; 4],
    [pico_line, pico_bare, basename]: [usize; 3],
    residue: &BTreeMap<String, usize>,
    rootless_total: usize,
) -> BTreeMap<String, usize> {
    [
        ("line-form", line),
        ("bare", bare),
        ("root-less line-form", rootless_line),
        ("root-less bare", rootless_bare),
        ("root-less, of every segment,", rootless_total),
        ("pico line-form", pico_line),
        ("pico bare", pico_bare),
        ("foreign basename line-form", basename),
    ]
    .into_iter()
    .map(|(name, n)| (name.to_string(), n))
    .chain(
        residue
            .iter()
            .map(|(seg, n)| (format!("root-less `{seg}`"), *n)),
    )
    .collect()
}

/// The verdict of the form arm over `corpus`, as findings a parent's can be taken off of: one for
/// each citation a ratchet is off the budget of its own tree by, so a tree that stands no farther
/// from its budget than its parent did has no finding of its own, and a budget set off the count has.
/// Both trees are counted by the rules of this build: what a change of those rules does to the counts
/// is Layer Z's to say.
fn off_budget(
    corpus: &Corpus,
    moved: &BTreeSet<String>,
    built: &Budgets,
) -> Result<Vec<Found>, String> {
    let tree = Tree::of_corpus(
        corpus,
        PicoCheckout::unrecorded(),
        ZenohCCheckout::unpinned(),
    );
    let taught = rootless_candidates(&tree.cited, &own_directory_names(&tree.files));
    let candidates: BTreeSet<String> = taught
        .iter()
        .filter(|seg| !ROOTLESS_SEGMENTS.contains(&seg.as_str()))
        .cloned()
        .collect();
    let mut found = Vec::new();
    let mut say = |key: String, text: String| found.push(Found { key, text });

    let (counts, _) = scan(&tree.cited, None, None);
    let pico_anchored = scan_pico(&tree.cited, None).0.anchored;
    for (empty, what) in [
        (counts.anchored == 0, "no citation uses the anchored form"),
        (
            counts.gone == 0,
            "no citation uses the `path` @ REMOVED form",
        ),
        (
            taught.is_empty(),
            "no rooted citation teaches a root-less segment",
        ),
        (
            corpus.gitlinks().contains_key(PICO_ROOT) && pico_anchored == 0,
            "no pico citation uses the anchored form",
        ),
    ] {
        if empty {
            let text = format!("{what}, so the arm that grades it could never fail");
            say(what.to_string(), text);
        }
    }
    if !resolution_arm_is_wired(tree.runci.as_deref()) {
        let text = format!("no live line of {RUNCI} runs this gate with `--check --resolve`");
        say("unwired".to_string(), text);
    }

    let got = tallies(&tree.cited, &tree.names, &candidates);
    let budget = budgeted(&budgets_of(corpus, built)?);
    let of_file: Vec<(&str, BTreeMap<String, usize>)> = tree
        .cited
        .iter()
        .filter(|file| moved.contains(&file.rel))
        .map(|file| {
            let one = tallies(std::slice::from_ref(file), &tree.names, &candidates);
            (file.rel.as_str(), one)
        })
        .collect();
    for name in got.keys().chain(budget.keys()).collect::<BTreeSet<_>>() {
        let (got, budget) = (
            got.get(name).copied().unwrap_or(0),
            budget.get(name).copied().unwrap_or(0),
        );
        if got > budget {
            let holders: Vec<String> = of_file
                .iter()
                .filter_map(|(rel, n)| {
                    n.get(name)
                        .filter(|n| **n > 0)
                        .map(|n| format!("{rel} x{n}"))
                })
                .collect();
            let where_ = if holders.is_empty() {
                "none of the files it moves holds one, so a rooted citation, a tracked name or a \
                 budget it moves did"
                    .to_string()
            } else {
                format!("the files it moves hold {}", holders.join(", "))
            };
            for k in 1..=got - budget {
                say(
                    format!("{name} over by {k}"),
                    format!(
                        "{got} {name} citation(s), budget {budget}: this change added one; {where_}. \
                         Write it as `path` @ `needle`, the path with its root; never raise the \
                         budget."
                    ),
                );
            }
        }
        for k in 1..=budget.saturating_sub(got) {
            say(
                format!("{name} under by {k}"),
                format!(
                    "{got} {name} citation(s), budget {budget}: this change removed one. Lower the \
                     budget to {got} in {SOURCE} in the same commit."
                ),
            );
        }
    }
    Ok(found)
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
    let mut files = Vec::new();
    let mut missing = Vec::new();
    let prose = cx.tracer().outside(PROSE);
    for given in paths {
        match prose.canonicalize(given) {
            Ok(resolved) if prose.is_file(&resolved) => files.push((given, resolved)),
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
    let cited: Vec<Cited> = files
        .iter()
        .filter_map(|(given, path)| Cited::of_bytes(given, &prose.read(path).ok()?))
        .collect();
    graded_prose(files.len(), &cited, &pin)
}

/// The report of the prose files `cited`, `named` of them given: each citation it refuses is one
/// line, `<file as it was given>:<line>: <why>`.
fn graded_prose(named: usize, cited: &[Cited], pin: &Pin) -> Report {
    let mut report = Report::default();
    let loc = rootless_locations(pin);
    let mut counts = Counts::default();
    let mut refused = Vec::new();
    for file in cited {
        let scanned = scan_file(&file.rel, &file.text, Some(pin), Some(&loc));
        counts.add(&scanned.counts);
        let unanchored = scanned
            .unanchored
            .into_iter()
            .map(|(line, cite)| (line, format!("`{cite}` is not anchored")));
        let resolved = scanned
            .findings
            .into_iter()
            .map(|f| (f.line.unwrap_or(1), f.detail));
        let mut of_file: Vec<(usize, String)> = unanchored.chain(resolved).collect();
        of_file.sort();
        refused.extend(
            of_file
                .into_iter()
                .map(|(line, why)| format!("{}:{line}: {why}", file.rel)),
        );
    }
    report.out(format!(
        "ledger-citation: {named} prose file(s), {} anchored, {} bare, {} line-form, {}/{} root-less \
         bare/line, {} @ REMOVED, {} @ ABSENT",
        counts.anchored,
        counts.bare,
        counts.line,
        counts.rootless_bare,
        counts.rootless_line,
        counts.gone,
        counts.absent
    ));
    if refused.is_empty() {
        return report;
    }
    report.err(
        "ledger-citation: FAIL -- upstream citation(s) of this prose do not hold, and a changelog \
         entry FREEZES on append:",
    );
    for line in &refused {
        report.err(format!("  - {line}"));
    }
    report.err(
        "  Write each as `path` @ `needle`, BOTH halves backticked and on ONE line. The \
         anchor's leader set is // /// //! # #! * and a markdown '- ' bullet is not in it, so \
         a citation wrapped across two bullets is silently demoted to bare.",
    );
    report.code = 1;
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive the verdicts"),
    Arg::flag(&["--resolve"], "resolve").help("also resolve every path and needle against the pinned checkout (requires one; without this flag only the FORM arm runs)"),
    Arg::flag(&["--resolve-if-pinned"], "resolve_if_pinned").help("resolve when a correctly-pinned checkout is reachable, and ANNOUNCE a form-only run when none is (for a git hook, where the checkout is a fact about the machine and not about the push)"),
    Arg::any(&["--prose"], "prose").metavar("FILE").help("grade a ROUND'S OWN prose files before they are appended to the changelog, refusing any upstream citation that is not anchored (see `check_prose`)"),
    Arg::any(&["--lines"], "lines").metavar("FILE").help("print each anchor of the tracked FILEs as the path and line its needle first occurs on, at the pin or at the submodule's commit (a reading aid that grades nothing)"),
])
.description("Upstream claims must resolve against the pinned checkout.");

fn main_report(cx: &Context, argv: &[String]) -> Report {
    let args = match CLI.parse(prog(GATE), argv) {
        Ok(args) => args,
        Err(stop) => return stop.into(),
    };
    if args.flag("selftest") {
        return selftest(cx);
    }
    if let Some(paths) = args.values("prose") {
        return check_prose(cx, paths);
    }
    if let Some(paths) = args.values("lines") {
        return anchor_lines(cx, paths);
    }
    let pin = match pinned(cx) {
        Ok(pin) => pin,
        Err(message) => return Report::refused(message),
    };
    let (resolve, notice) = resolve_mode(
        args.flag("resolve"),
        args.flag("resolve_if_pinned"),
        pin.is_some(),
    );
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

/// `--lines`: each anchor of the tracked files `paths`, as `<file>: <path>:<line>` where its
/// needle first occurs at the pin (a zenoh path) or at the submodule's commit (a zenoh-pico path).
/// A reader that needs line numbers reads them here; the tree keeps its anchors, and nothing is
/// graded. Refused: no file given, a file the tree does not track, and an anchor that does not
/// resolve.
pub fn anchor_lines(cx: &Context, paths: &[String]) -> Report {
    const WHO: &str = "upstream-citation-anchor --lines";
    let mut report = Report::default();
    if paths.is_empty() {
        report.err(format!("{WHO}: FAIL -- no file given"));
        report.code = 1;
        return report;
    }
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(error) => return Report::refused(error.to_string()),
    };
    let pin = match pinned(cx) {
        Ok(pin) => pin,
        Err(message) => return Report::refused(message),
    };
    let pico = match pico_checkout(cx) {
        Ok(pico) => pico,
        Err(message) => return Report::refused(message),
    };
    let source = CheckoutSource {
        dir: pico.dir.as_deref().map(|dir| CheckoutDir {
            dir,
            reader: pico.tracer.outside(PICO_CHECKOUT),
        }),
        root: PICO_ROOT,
        cache: Mutex::new(HashMap::new()),
    };
    for rel in paths {
        let Ok(Some(text)) = corpus.text(rel) else {
            report.err(format!(
                "{WHO}: FAIL -- {rel} is no tracked file of this tree"
            ));
            report.code = 1;
            continue;
        };
        let cited = Cited::new(rel, text);
        for line in anchor_lines_of(&cited.text, pin.as_ref(), |path| source.get(path)) {
            match line {
                Ok(line) => report.out(format!("{rel}: {line}")),
                Err(why) => {
                    report.err(format!("{WHO}: FAIL -- {rel}: {why}"));
                    report.code = 1;
                }
            }
        }
    }
    report
}

/// The anchors of `text` in the order they are written, each as `<path>:<line>` of its needle's
/// first occurrence: a zenoh path read from `pin`, a zenoh-pico path from `pico`. Why an anchor
/// has no line, otherwise: its file or its needle is not there, or no pin was given to read a zenoh
/// path from.
fn anchor_lines_of(
    text: &str,
    pin: Option<&Pin>,
    pico: impl Fn(&str) -> Option<Arc<str>>,
) -> Vec<Result<String, String>> {
    let at = |path: &str, needle: &str, body: Option<Arc<str>>| match body {
        None => Err(format!("`{path}` is not there")),
        Some(body) => match body.find(needle) {
            None => Err(format!("`{needle}` does not occur in `{path}`")),
            Some(offset) => Ok(format!(
                "{path}:{}",
                body[..offset].matches('\n').count() + 1
            )),
        },
    };
    let mut found: Vec<(usize, Result<String, String>)> = Vec::new();
    for m in &ANCHOR_CITE.finditer(text) {
        let (path, needle) = (m.g(1), m.g(2));
        let line = match pin {
            None => Err(format!("`{path}`: no pinned checkout is reachable")),
            Some(pin) => at(path, needle, pin.is_file(path).then(|| pin.text(path))),
        };
        found.push((m.start, line));
    }
    for m in &PICO_ANCHOR_CITE.finditer(text) {
        found.push((m.start, at(m.g(1), m.g(2), pico(m.g(1)))));
    }
    found.sort_by_key(|(start, _)| *start);
    found.into_iter().map(|(_, line)| line).collect()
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
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/upstream_citation_anchor_gate.py")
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

    /// The zenoh-c checkout the resolution arm resolves the zenoh-c axis against, which the oracle
    /// lane's job provisions before it runs.
    #[cfg(test)]
    fn fixtures(&self) -> &'static [&'static str] {
        &["zenoh-c"]
    }

    /// The resolution arm the oracle lane runs, and a round's prose, which this gate reads from
    /// the working directory: in a test, the crate's own.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--check", "--resolve"], &["--prose", "../README.md"]]
    }

    fn check(&self, cx: &Context) -> Report {
        main_report(cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|p| !skipped(p) || nameable(p));
        asked.then(|| screen(tree, &moved.paths, &Budgets::tree()))
    }

    /// Every file of the tree is read: a count is the tree's, whichever files moved it.
    fn change_whole(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        Some(off_budget(tree, &moved.paths, &Budgets::tree()))
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        main_report(cx, argv)
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

/// `selftest`: every case over its fixtures, this file's own text judged against the candidate
/// segments of the tree at `cx`.
pub fn selftest(cx: &Context) -> Report {
    // Only the tree's cited segments are read here, so the zenoh-c checkout is no input of it.
    let own_candidates = cx
        .corpus()
        .map_err(|e| e.to_string())
        .and_then(|corpus| {
            Ok(Tree::of_corpus(
                corpus,
                pico_checkout(cx)?,
                ZenohCCheckout::unpinned(),
            ))
        })
        .map(|tree| rootless_candidates(&tree.cited, &own_directory_names(&tree.files)));
    match own_candidates {
        Ok(own_candidates) => selftest_with(cx.tracer(), &own_candidates),
        Err(message) => Report::refused(format!(
            "  upstream-citation-anchor: SELFTEST FAIL -- the tree cannot be read: {message}"
        )),
    }
}

/// The selftest, with the tree's candidate segments given.
fn selftest_with(tracer: &Tracer, own_candidates: &BTreeSet<String>) -> Report {
    let fx = match Fx::new(tracer) {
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
    and run() refusing a pico line over budget and passing it on budget. The zenoh-c axis: a \
    wrapped anchor and one in a TOML string counted once and resolved, a line and a bare path \
    in no bucket of either axis, a DEAD needle and a missing file each a finding, no checkout \
    counting the same and resolving nothing, the pinned version and the manifest's read, and \
    run() refusing a dead anchor and a --resolve with no checkout while passing one that \
    resolves";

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
    zenoh_c: PathBuf,
    tracer: Tracer,
    n: Names,
}

/// The needles of the README cases.
const NEEDLE_NET: &str = "let scout: ScoutingMessage = Scout {";
const NEEDLE_SRC: &str = "pub const VERSION: u8 = 0x09;";

impl Fx {
    /// The pico checkout the cases resolve against.
    fn pico_dir(&self) -> CheckoutDir<'_> {
        CheckoutDir {
            dir: &self.pico,
            reader: self.tracer.outside(FIXTURES),
        }
    }

    /// The zenoh-c checkout the cases resolve against.
    fn zenoh_c_dir(&self) -> CheckoutDir<'_> {
        CheckoutDir {
            dir: &self.zenoh_c,
            reader: self.tracer.outside(FIXTURES),
        }
    }

    fn new(tracer: &Tracer) -> Result<Fx, String> {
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
        put(
            &p(&["zenoh-c", "src", "get.rs"]),
            "fn a() {}\nfn zc_keeper() {}\n",
        )?;
        put(
            &p(&["pico", "cmake", "feature_config.cmake"]),
            "# defaults\nset(FRAG_MAX_SIZE 4096 CACHE STRING \"x\")\n",
        )?;
        let pin = |name: &str| Pin::at(&base.join(name).to_string_lossy(), tracer, FIXTURES);
        Ok(Fx {
            pin: pin("ref"),
            pin2: pin("ref2"),
            pin3: pin("ref3"),
            pin4: pin("ref4"),
            pico: base.join("pico"),
            zenoh_c: base.join("zenoh-c"),
            tracer: tracer.clone(),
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

/// One selftest case, run against the selftest's state.
type Case = fn(&mut Sel);

/// The selftest's cases, in the script's order; each is a cargo test too.
const CASES: &[(&str, Case)] = &[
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
    ("pico_cmake", case_pico_cmake),
    ("pico_run", case_pico_run),
    ("zenoh_c_axis", case_zenoh_c_axis),
    ("zenoh_c_run", case_zenoh_c_run),
    ("resolve_mode", case_resolve_mode),
    ("resolved_spans", case_resolved_spans),
    ("anchor_lines", case_anchor_lines),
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
    let pico_text =
        |body: &str, dir: Option<CheckoutDir<'_>>| scan_pico(&[Cited::new("f.rs", body)], dir);
    let good = format!("// `{src}` @\n// `int pico_keeper(void)`\n// {src}:2 and {cfg}\n");
    let (c, f) = pico_text(&good, Some(fx.pico_dir()));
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
        let (qc, qf) = scan_pico(&[Cited::new(name, &body)], Some(fx.pico_dir()));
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
    let (dc, df) = pico_text(&dead, Some(fx.pico_dir()));
    if pico_verdict(&dc, &df, 0, true, &on).0 != 1 {
        s.fail("pico axis: a DEAD needle did not turn the verdict to 1");
    }
    let (pc, pf) = pico_text(&good.replace(":2 ", ":9 "), Some(fx.pico_dir()));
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

/// A default of a pico build is cited from its CMake file in each form, and an anchor to it
/// resolves at the submodule's commit.
fn case_pico_cmake(s: &mut Sel) {
    let fx = s.fx;
    let cmake = p(&[PICO_ROOT, "cmake", "feature_config.cmake"]);
    let body = format!(
        "// `{cmake}` @ `set(FRAG_MAX_SIZE 4096`\n// {cmake}:2 and {cmake}\n// {cmake}.in\n"
    );
    let (c, f) = scan_pico(&[Cited::new("f.rs", &body)], Some(fx.pico_dir()));
    let one_each = PicoCounts {
        anchored: 1,
        line: 1,
        bare: 1,
    };
    if c != one_each || !f.is_empty() {
        s.fail(format!(
            "pico cmake: an anchor, a line and a bare path of a CMake file must count one each \
             with no finding, and a longer extension none, got {} {}",
            c.repr(),
            findings_repr(&f)
        ));
    }
    let dead = body.replace("4096", "8192");
    let (_, df) = scan_pico(&[Cited::new("f.rs", &dead)], Some(fx.pico_dir()));
    if df.len() != 1 {
        s.fail(format!(
            "pico cmake: a needle the CMake file does not hold must be one finding, got {}",
            findings_repr(&df)
        ));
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

/// The zenoh-c paths the zenoh-c cases cite: one the fixture checkout has, one it lacks.
fn zenoh_c_paths() -> (String, String) {
    (
        p(&[ZENOH_C_ROOT, "src", "get.rs"]),
        p(&[ZENOH_C_ROOT, "src", "gone.rs"]),
    )
}

/// A zenoh-c checkout the tree pins: the fixture's, or none.
fn zenoh_c_pinned(dir: Option<&Path>) -> ZenohCCheckout {
    ZenohCCheckout {
        dir: dir.map(Path::to_path_buf),
        tracer: Tracer::default(),
        pinned: true,
        why: "no checkout in this fixture".to_string(),
    }
}

fn case_zenoh_c_axis(s: &mut Sel) {
    let fx = s.fx;
    let (src, gone) = zenoh_c_paths();
    let one =
        |body: &str, dir: Option<CheckoutDir<'_>>| scan_zenoh_c(&[Cited::new("f.rs", body)], dir);
    let good = format!("// `{src}` @\n// `fn zc_keeper()`\n// {src}:2 and {src}\n");
    let (n, f) = one(&good, Some(fx.zenoh_c_dir()));
    if n != 1 || !f.is_empty() {
        s.fail(format!(
            "zenoh-c axis: a wrapped anchor must count once with no finding, and a line and a \
             bare path of zenoh-c not at all, got {n} {}",
            findings_repr(&f)
        ));
    }
    let toml = format!("basis = \"upstream: `{src}` @ `fn zc_keeper()`\"\n");
    let (tn, tf) = scan_zenoh_c(&[Cited::new("q.toml", &toml)], Some(fx.zenoh_c_dir()));
    if tn != 1 || !tf.is_empty() {
        s.fail(format!(
            "zenoh-c axis: an anchor in a TOML string must count once and resolve, got {tn} {}",
            findings_repr(&tf)
        ));
    }
    let dead = good.replace("zc_keeper", "zc_gone");
    let (dn, df) = one(&dead, Some(fx.zenoh_c_dir()));
    if dn != 1 || df.len() != 1 {
        s.fail(format!(
            "zenoh-c axis: a DEAD needle must be one finding, got {dn} {}",
            findings_repr(&df)
        ));
    }
    let (mn, mf) = one(&format!("// `{gone}` @ `fn a()`\n"), Some(fx.zenoh_c_dir()));
    if mn != 1 || mf.len() != 1 {
        s.fail(format!(
            "zenoh-c axis: a file the checkout lacks must be one finding, got {mn} {}",
            findings_repr(&mf)
        ));
    }
    let (nn, nf) = one(&dead, None);
    if nn != 1 || !nf.is_empty() {
        s.fail(format!(
            "zenoh-c axis: with no checkout it must count the same and resolve nothing, got \
             {nn} {}",
            findings_repr(&nf)
        ));
    }
    let (zc, _) = scan(&[Cited::new("f.rs", &good)], None, None);
    if zc.anchored + zc.line + zc.bare + zc.rootless_line + zc.rootless_bare != 0 {
        s.fail("zenoh-c axis: a zenoh-c path must be in no bucket of the zenoh axis");
    }
    let here = zenoh_c_pinned(Some(&fx.zenoh_c));
    let absent = zenoh_c_pinned(None);
    for (label, refused, want) in [
        (
            "--resolve with an anchor and no checkout",
            zenoh_c_verdict(1, &[], &absent, true),
            true,
        ),
        (
            "the form arm with no checkout",
            zenoh_c_verdict(1, &[], &absent, false),
            false,
        ),
        (
            "--resolve with the checkout",
            zenoh_c_verdict(1, &[], &here, true),
            false,
        ),
        (
            "a pinned tree that anchors none",
            zenoh_c_verdict(0, &[], &here, false),
            true,
        ),
        (
            "a tree that pins no zenoh-c",
            zenoh_c_verdict(0, &[], &ZenohCCheckout::unpinned(), true),
            false,
        ),
        ("a dead needle", zenoh_c_verdict(1, &df, &here, true), true),
    ] {
        if refused.is_empty() == want {
            s.fail(format!(
                "zenoh-c verdict on {label}: expected {}, got {}",
                if want { "a refusal" } else { "none" },
                crate::text::py_str_list(&refused)
            ));
        }
    }
    let pin = "# the pin\nZENOH_C_VERSION=1.2.3\nZENOH_C_ARCHIVE=x\n";
    if zenoh_c_pinned_version(pin).as_deref() != Some("1.2.3")
        || zenoh_c_pinned_version("ZENOH_C_VERSION=\n").is_some()
    {
        s.fail("zenoh-c axis: the pinned version is the value of the ZENOH_C_VERSION line");
    }
    let manifest = "[package]\nname = \"zenohc\"\nversion = \"9.8.7\"\n[dependencies]\n\
                    zenoh = { version = \"1\" }\n";
    if manifest_version(manifest) != Some("9.8.7")
        || manifest_version("version.workspace = true\nversion = \"2\"\n") != Some("2")
    {
        s.fail("zenoh-c axis: a manifest's version is its first `version = \"...\"` line");
    }
    if ZENOH_C_ANCHOR_CITE.search(OWN) {
        s.fail(
            "this file writes a zenoh-c anchor; assemble its path from segments so the gate \
             does not cite zenoh-c",
        );
    }
}

fn case_zenoh_c_run(s: &mut Sel) {
    let fx = s.fx;
    let n = &fx.n;
    let (src, _) = zenoh_c_paths();
    let tree_of = |needle: &str, dir: Option<&Path>| {
        let mut tree = repo(
            &format!(
                "// `{}` @ `fn keeper()`\n{}// `{src}` @ `{needle}`\n",
                n.unicast, n.mark
            ),
            &[],
        );
        // An untraced reader: run() names each read the pinned zenoh-c checkout's, and these
        // are the selftest's own fixtures.
        tree.zenoh_c = zenoh_c_pinned(dir);
        tree
    };
    let pin = Some(&fx.pin);
    let rows = vec![
        (
            "a zenoh-c anchor that resolves",
            s.verdict(
                &tree_of("fn zc_keeper()", Some(&fx.zenoh_c)),
                pin,
                true,
                zero(0, 0),
            ),
            0,
        ),
        (
            "a zenoh-c anchor whose needle is gone",
            s.verdict(
                &tree_of("fn zc_gone()", Some(&fx.zenoh_c)),
                pin,
                true,
                zero(0, 0),
            ),
            1,
        ),
        (
            "a zenoh-c anchor with no checkout to resolve it",
            s.verdict(&tree_of("fn zc_keeper()", None), pin, true, zero(0, 0)),
            1,
        ),
    ];
    s.rows(rows);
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

/// `--lines` reads each anchor's line where its needle first occurs, in the order the anchors are
/// written, and says why an anchor has none.
fn case_anchor_lines(s: &mut Sel) {
    let fx = s.fx;
    let protocol = p(&["commons", "zenoh-protocol", "src", "lib.rs"]);
    let (src, _, _) = pico_paths();
    let source = CheckoutSource {
        dir: Some(fx.pico_dir()),
        root: PICO_ROOT,
        cache: Mutex::new(HashMap::new()),
    };
    let text = format!(
        "// `{src}` @ `int pico_keeper(void)`\n// `{protocol}` @ `{NEEDLE_SRC}`\n\
         // `{src}` @ `int pico_gone(void)`\n"
    );
    let got = anchor_lines_of(&text, Some(&fx.pin4), |path| source.get(path));
    let want: Vec<Result<String, String>> = vec![
        Ok(format!("{src}:2")),
        Ok(format!("{protocol}:1")),
        Err(format!("`int pico_gone(void)` does not occur in `{src}`")),
    ];
    if got != want {
        s.fail(format!("anchor lines: got {got:?}, want {want:?}"));
    }
    let unpinned = anchor_lines_of(&text, None, |path| source.get(path));
    let no_pin = format!("`{protocol}`: no pinned checkout is reachable");
    if unpinned.get(1) != Some(&Err(no_pin)) {
        s.fail(format!(
            "anchor lines: a zenoh anchor with no pin must say so, got {unpinned:?}"
        ));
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
        let fx = Fx::new(&Tracer::default()).expect("the fixtures");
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
    fn zenoh_c_axis_counts_each_anchor_once_and_resolves_it() {
        holds("zenoh_c_axis");
    }

    #[test]
    fn zenoh_c_run_refuses_a_dead_anchor_and_a_resolution_with_no_checkout() {
        holds("zenoh_c_run");
    }

    #[test]
    fn empty_fixture_counts_nothing() {
        holds("empty_fixture");
    }

    /// What a change from `before` to `after` is told, its parent's findings taken off: nothing
    /// where the screen has nothing new, as `change.rs` asks it.
    fn told(before: &[(&str, &str)], after: &[(&str, &str)], budgets: &Budgets) -> Vec<String> {
        let of = |files: &[(&str, &str)]| -> BTreeMap<String, String> {
            let own = |(p, t): &(&str, &str)| (p.to_string(), t.to_string());
            files.iter().map(own).collect()
        };
        let (was, is) = (of(before), of(after));
        let moved: BTreeSet<String> = was
            .keys()
            .chain(is.keys())
            .filter(|path| was.get(*path) != is.get(*path))
            .cloned()
            .collect();
        let (was, is) = (Corpus::in_memory(was), Corpus::in_memory(is));
        let fresh = |ask: &dyn Fn(&Corpus) -> Vec<Found>| -> Vec<Found> {
            let had: BTreeSet<String> = ask(&was).into_iter().map(|f| f.key).collect();
            let mut found = ask(&is);
            found.retain(|f| !had.contains(&f.key));
            found
        };
        if fresh(&|corpus| screen(corpus, &moved, budgets).unwrap()).is_empty() {
            return Vec::new();
        }
        let mut said: Vec<String> = fresh(&|corpus| off_budget(corpus, &moved, budgets).unwrap())
            .into_iter()
            .map(|f| f.text)
            .collect();
        said.dedup();
        said
    }

    /// A line-form citation of line `n`, assembled as every path of these fixtures is.
    fn line_cite(n: usize) -> String {
        format!(
            "{}:{n}\n",
            p(&["io", "zenoh-link-commons", "src", "unicast.rs"])
        )
    }

    #[test]
    fn change_refuses_the_citation_it_adds_and_names_its_file() {
        let (one, two) = (line_cite(1), line_cite(1) + &line_cite(2));
        let said = told(
            &[("docs/a.md", &one), ("docs/b.md", "prose\n")],
            &[("docs/a.md", &one), ("docs/b.md", &line_cite(2))],
            &zero(1, 0),
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("2 line-form citation(s), budget 1: this change added one; the files it moves hold docs/b.md x1."),
            "{said:?}"
        );
        // Red when the excess a parent has is laid on a change that adds none, or on one that repays some.
        let none: Vec<String> = Vec::new();
        let more = format!("Moved.\n{two}");
        assert_eq!(
            told(&[("docs/a.md", &two)], &[("docs/a.md", &more)], &zero(0, 0)),
            none
        );
        assert_eq!(
            told(&[("docs/a.md", &two)], &[("docs/a.md", &one)], &zero(0, 0)),
            none
        );
        // Red when an excess of the parent hides the one added to it.
        assert_eq!(
            told(&[("docs/a.md", &one)], &[("docs/a.md", &two)], &zero(0, 0)).len(),
            1
        );
    }

    #[test]
    fn change_refuses_a_removed_citation_whose_budget_stayed() {
        let one = line_cite(1);
        for after in [&[("docs/a.md", "prose\n")][..], &[][..]] {
            let said = told(&[("docs/a.md", &one)], after, &zero(1, 0));
            // Red when a file taken away, or one left with no citation, is asked nothing.
            assert!(
                said.iter().any(|s| s.starts_with(
                    "0 line-form citation(s), budget 1: this change removed one. Lower the budget to 0 in"
                )),
                "{said:?}"
            );
        }
    }

    /// This file as a tree whose budgets are `budgets` has it.
    fn stating(budgets: &Budgets) -> String {
        let rows: String = budgets
            .residue
            .iter()
            .map(|(seg, n)| format!("\n    (\"{seg}\", {n}),"))
            .collect();
        let figures: String = [
            ("line", budgets.line),
            ("bare", budgets.bare),
            ("rootless_line", budgets.rootless_line),
            ("rootless_bare", budgets.rootless_bare),
            ("rootless_stale_line", budgets.rootless_stale_line),
            ("rootless_total", budgets.rootless_total),
            ("pico_line", budgets.pico_line),
            ("pico_bare", budgets.pico_bare),
            ("basename_line", budgets.basename_line),
        ]
        .iter()
        .map(|(name, n)| format!("            {name}: {n},\n"))
        .collect();
        format!(
            "const RESIDUE_ROWS: [(&str, usize); {}] = [{rows}\n];\n\nimpl Budgets {{\n    \
             pub fn tree() -> Budgets {{\n        Budgets {{\n{figures}        }}\n    }}\n}}\n",
            budgets.residue.len()
        )
    }

    #[test]
    fn stated_reads_the_budgets_this_file_was_built_with() {
        let own = stated(OWN).expect("this file states its budgets");
        assert_eq!(budgeted(&own), budgeted(&Budgets::tree()));
        assert_eq!(own.rootless_stale_line, Budgets::tree().rootless_stale_line);
        let budgets = with(zero(3, 1), |b| b.residue = row(OTHER, 2));
        let read = stated(&stating(&budgets)).expect("the fixture states its budgets");
        assert_eq!(budgeted(&read), budgeted(&budgets));
        // Red when a text that leaves one out is read as stating some.
        assert!(stated("before").is_none());
        assert!(stated(&stating(&budgets).replace("            bare: 1,\n", "")).is_none());
        assert!(stated(&stating(&budgets).replace(", 2),", ", two),")).is_none());
    }

    #[test]
    fn change_answers_for_a_budget_it_sets_off_the_count() {
        let one = line_cite(1);
        let none: Vec<String> = Vec::new();
        let of = |line: usize| stating(&zero(line, 0));
        let asked = |was: &str, is: &str| {
            told(
                &[("docs/a.md", &one), (SOURCE, was)],
                &[("docs/a.md", &one), (SOURCE, is)],
                &zero(0, 0),
            )
        };
        // Red when a budget set off the count passes because the parent is off the new one too.
        let said = asked(&of(1), &of(0));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("1 line-form citation(s), budget 0: this change added one"),
            "{said:?}"
        );
        // The parent is one over, the change two under.
        let said = asked(&of(0), &of(3));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("1 line-form citation(s), budget 3: this change removed one"),
            "{said:?}"
        );
        // Red when the change that sets a budget right is told of the one it stood on.
        assert_eq!(asked(&of(0), &of(1)), none);
    }

    #[test]
    fn change_leaves_the_excess_of_a_parent_whatever_else_of_this_file_it_moves() {
        let (one, two) = (line_cite(1), line_cite(1) + &line_cite(2));
        let three = format!("{two}{}", line_cite(3));
        let none: Vec<String> = Vec::new();
        let of = |line: usize| stating(&zero(line, 0));
        let edited = of(1) + "// More.\n";
        // Red when an edit of this file that moves no budget answers for the parent's count.
        let was = of(1);
        let before = [("docs/a.md", two.as_str()), (SOURCE, was.as_str())];
        let after = |text| [("docs/a.md", text), (SOURCE, edited.as_str())];
        assert_eq!(told(&before, &after(&two), &zero(1, 0)), none);
        assert_eq!(told(&before, &after(&three), &zero(1, 0)).len(), 1);
        // Red when a parent that has no such file yet has no excess to take off.
        assert_eq!(
            told(&[("docs/a.md", &two)], &after(&two), &zero(1, 0)),
            none
        );
        // Red when the parent's excess is of its count and not of its distance: the change repays
        // one citation with its budget, and the one over is still the parent's.
        let repaid = of(0);
        let after = [("docs/a.md", one.as_str()), (SOURCE, repaid.as_str())];
        assert_eq!(told(&before, &after, &zero(1, 0)), none);
    }

    #[test]
    fn change_sees_the_counts_a_tracked_name_and_a_rooted_citation_move() {
        let cites = format!("{}:3\n", ["unique", "rs"].join("."));
        let named = p(&["crates", "x", &["unique", "rs"].join(".")]);
        let budgets = with(zero(0, 0), |b| b.basename_line = 1);
        let said = told(
            &[("docs/a.md", &cites)],
            &[("docs/a.md", &cites), (&named, "fn f() {}\n")],
            &budgets,
        );
        // Red when only the moved files' own citations are screened: this one moved none.
        assert!(
            said.iter()
                .any(|s| s.starts_with("0 foreign basename line-form citation(s), budget 1")),
            "{said:?}"
        );
        let n = Names::new();
        let token = format!("{}\n", n.rl_other);
        let rooted = format!("`{}` @ `needle`\n", n.rooted_other);
        let said = told(
            &[("docs/a.md", &token), ("docs/b.md", "prose\n")],
            &[("docs/a.md", &token), ("docs/b.md", &rooted)],
            &zero(0, 0),
        );
        // Red when a citation that exposes a token of another file is told of no file at all.
        let opening = format!(
            "1 root-less `{OTHER}` citation(s), budget 0: this change added one; none of the files"
        );
        assert!(said.iter().any(|s| s.starts_with(&opening)), "{said:?}");
    }

    #[test]
    fn change_is_not_asked_of_what_is_no_prose_of_the_tree() {
        let moved = |path: &str| Moved {
            paths: BTreeSet::from([path.to_string()]),
            added: BTreeSet::new(),
        };
        let corpus = Corpus::in_memory([("docs/a.md", "prose\n")]);
        assert!(GATE
            .change(&corpus, &moved("docs/.atomic/store.json"))
            .is_none());
        assert!(GATE.change(&corpus, &moved("docs/a.md")).is_some());
        // Red when a generated file whose name a citation can hold is passed over.
        assert!(GATE
            .change(&corpus, &moved(&p(&["out", "unique.rs"])))
            .is_some());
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
    fn pico_cmake_cites_a_build_default_in_each_form() {
        holds("pico_cmake");
    }

    #[test]
    fn anchor_lines_read_each_needle_line_in_order() {
        holds("anchor_lines");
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
        let report = selftest_with(&Tracer::default(), &proxy_candidates());
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.ends_with(&format!("{PASSED}\n")));
        assert!(!report.stderr.contains("SELFTEST FAIL"));
        assert_eq!(CASES.len(), 22);
    }

    #[test]
    fn a_rounds_prose_is_refused_by_the_file_and_line_of_each_citation() {
        let fx = Fx::new(&Tracer::default()).expect("the fixtures");
        let n = &fx.n;
        // The anchor holds more bytes than characters before it and runs over a line end, so a line
        // read off the blanked text, or off its bytes, is another line.
        let held = format!(
            "\u{d55c}\u{ae00} `{}` @\n/// `fn keeper()` holds.\n",
            n.unicast
        );
        let wrong = Cited::new(
            "round/decision.txt",
            &format!(
                "{held}Then {} alone.\n\nAnd {}:99, and `{}` @ `fn vanished()`.\n{}\n",
                n.unicast, n.unicast, n.unicast, n.rl
            ),
        );
        let clean = Cited::new("round/carry.txt", &held);
        let report = graded_prose(4, &[clean.clone(), wrong], &fx.pin);
        assert_eq!(report.code, 1);
        let refused: Vec<&str> = report
            .stderr
            .lines()
            .filter_map(|l| l.strip_prefix("  - "))
            .collect();
        assert_eq!(
            refused,
            [
                format!("round/decision.txt:3: `{}` is not anchored", n.unicast),
                format!("round/decision.txt:5: `{}:99` is not anchored", n.unicast),
                format!(
                    "round/decision.txt:5: `{}:99` is past the end of that file (2 lines) at the \
                     pin",
                    n.unicast
                ),
                format!(
                    "round/decision.txt:5: anchor `fn vanished()` does not occur in `{}` at the \
                     pin",
                    n.unicast
                ),
                format!("round/decision.txt:6: `{}` is not anchored", n.rl),
            ]
        );
        assert!(report.stdout.starts_with(
            "ledger-citation: 4 prose file(s), 3 anchored, 1 bare, 1 line-form, 1/0 "
        ));
        let report = graded_prose(1, &[clean], &fx.pin);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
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
    fn an_order_holds_in_the_block_its_anchor_opens() {
        let source =
            "    fn a() {\n        x();\n    }\n    fn b() {\n        if t {\n            \
                      y();\n        }\n        x();\n        y();\n    }\n";
        assert_eq!(out_of_order(source, "fn b()", &[]), None);
        assert_eq!(out_of_order(source, "fn b()", &["y();", "x();"]), None);
        // The second y after x is not the first.
        assert_eq!(
            out_of_order(source, "fn b()", &["x();", "y();"]),
            Some("y();")
        );
        // What the next function holds is not in the block.
        assert_eq!(
            out_of_order(source, "fn a()", &["x();", "y();"]),
            Some("y();")
        );
        assert_eq!(out_of_order(source, "fn c()", &["x();"]), Some("x();"));
        assert_eq!(
            out_of_order(source, "fn b()", &["x();", "x();"]),
            Some("x();")
        );
    }

    #[test]
    fn a_scan_reads_the_order_that_follows_an_anchor() {
        let dir = wz_corpus::scratch::TempDir::new("wz-upstream-citation-order-").unwrap();
        let path = p(&["zenoh", "src", "order.rs"]);
        let file = dir.path.join(&path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "fn start() {\n    bind();\n    dial();\n}\n").unwrap();
        let pin = Pin::at(&dir.path.to_string_lossy(), &Tracer::default(), FIXTURES);
        let found = |text: String| {
            let (counts, findings) = scan(&[Cited::new("a.rs", &text)], Some(&pin), None);
            assert_eq!((counts.anchored, counts.bare, counts.line), (1, 0, 0));
            findings.len()
        };
        let anchor = format!("/// `{path}` @ `fn start() {{`");
        assert_eq!(
            found(format!("{anchor} THEN `bind();`\n/// THEN `dial();`\n")),
            0
        );
        assert_eq!(
            found(format!("{anchor} THEN `dial();`\n/// THEN `bind();`\n")),
            1
        );
        // A THEN that follows something else is prose.
        assert_eq!(found(format!("{anchor}, and THEN `gone();`\n")), 0);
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
        let tracer = Tracer::default();
        let pin = Pin::at(&dir.path.to_string_lossy(), &tracer, FIXTURES);
        tracer.begin();
        let mut got = pin.glob(&file);
        let read: Vec<String> = tracer.end().iter().map(ToString::to_string).collect();
        assert_eq!(read, [FIXTURES]);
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

    const PROG: &str = "upstream_citation_anchor_gate.py";

    /// What the table reads from argv: the flags and the `--prose` files `main` reads, or
    /// `Err(None)` for the help and `Err(Some(message))` for argparse's error.
    type Read = Result<(bool, bool, bool, Option<Vec<String>>), Option<String>>;

    fn parsed(argv: &[&str]) -> Read {
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        match CLI.parse(PROG, &argv) {
            Ok(args) => Ok((
                args.flag("selftest"),
                args.flag("resolve"),
                args.flag("resolve_if_pinned"),
                args.values("prose").map(<[String]>::to_vec),
            )),
            Err(stop) if stop.code == 0 => Err(None),
            Err(stop) => Err(stop
                .stderr
                .trim_end()
                .rsplit_once(": error: ")
                .map(|(_, message)| message.to_string())),
        }
    }

    fn error(message: &str) -> Read {
        Err(Some(message.to_string()))
    }

    /// The usage line argparse prints, wrapped at 80 columns.
    fn usage() -> String {
        let indent = " ".repeat(40);
        format!(
            "usage: {PROG} [-h] [--check] [--selftest]\n{indent}[--resolve] [--resolve-if-pinned]\n\
             {indent}[--prose [FILE ...]]\n{indent}[--lines [FILE ...]]"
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
             {pad}citation that is not anchored (see `check_prose`)\n  \
             --lines [FILE ...]   print each anchor of the tracked FILEs as the path and\n\
             {pad}line its needle first occurs on, at the pin or at the\n\
             {pad}submodule's commit (a reading aid that grades nothing)\n",
            usage()
        )
    }

    #[test]
    fn the_arguments_are_read_as_argparse_reads_them() {
        assert_eq!(parsed(&[]), Ok((false, false, false, None)));
        assert_eq!(parsed(&["--check"]), Ok((false, false, false, None)));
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
            Ok((false, false, false, Some(Vec::new())))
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
        assert_eq!(parsed(&["--resolve-"]), Ok((false, false, true, None)));
        assert_eq!(
            parsed(&["--pro", "a", "--pro", "b"]),
            Ok((false, false, false, Some(vec!["b".to_string()])))
        );
        assert_eq!(
            parsed(&["--selftest", "--resolve"]),
            Ok((true, true, false, None))
        );
        assert_eq!(parsed(&["--bogus", "-h"]), Err(None));
        assert_eq!(parsed(&["-hh"]), Err(None));
        // Python 3.12.3 sets an unknown flag of a group aside and acts on `-h`.
        assert_eq!(parsed(&["-hx"]), Err(None));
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
