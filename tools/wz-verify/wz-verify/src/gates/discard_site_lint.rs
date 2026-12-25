// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `discard-site`: every site that discards captured evidence accounts for it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! discard_site_lint`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's. It takes no option and reads no argv.
//!
//! # The rule
//!
//! Every site that discards captured evidence accounts for it. A removal from a collection inside
//! the scanned sources (`.drain(`, `.remove(`, `.pop(`, `.pop_front(`, `.swap_remove(`,
//! `.retain(`) that drops what it takes is a finding unless its statement window holds an
//! accounting token, or it is registered with where what it takes is counted and why. `mem::take`
//! is not a removal in this sense: it moves the whole collection to a caller that still holds it.
//!
//! What a removal does with what it takes is read from its statement ([`taken`]):
//!
//! - a value bound to a name read after it, matched, returned, passed on or tested is used, and
//!   owes nothing;
//! - `let _ =`, a bare statement, a name never read and every `retain` drop it;
//! - a `drain` handed something other than a range, an awaited `drain()` and a `pop` given an
//!   argument are methods of their own, not removals.
//!
//! Test code holds no captured evidence: a file named as tests ([`test_file`]) and a module
//! compiled only for tests ([`test_lines`]) are not read.
//!
//! A registered row names the text that counts what it takes ([`Counted`]), and no function where the
//! file holds that text once: the count is what the row claims, and a function round it can be named
//! anew or split with the claim still true. The check fails when the text is gone, or stands in
//! several places and the row names no function, or one that does not hold it ([`unheld`]).
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's: the tracked files under the scanned directories and the
//!    untracked ones git does not ignore, where the Python globs the disk (an ignored `.rs` file
//!    under `crates/wz-capture/src` is read by the Python only). A directory is "readable" when
//!    the corpus holds a file under it.
//! 2. A file that is not UTF-8 is skipped here; the Python dies on it with a traceback.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// The scanned crates' source directories.
const SRCS: [&str; 4] = [
    "crates/wz-capture/src",
    "crates/wz-capi-dissect/src",
    "crates/wz-analyze/src",
    "crates/wz-replay/src",
];

/// Single files of crates the scan does not take whole.
const SRC_FILES: [&str; 5] = [
    "crates/wz-session-core/src/passive_messages.rs",
    "crates/wz-session-core/src/chunk_log.rs",
    "crates/wz-session-core/src/column_log.rs",
    "crates/wz-app-schema/src/proto_parse.rs",
    "crates/wz-app-schema/src/proto_schema.rs",
];

static REMOVAL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\.(drain|remove|pop|pop_front|swap_remove|retain)\s*\(",
        pyre::NONE,
    )
});

/// Anything that counts, censuses or hands the removed value to something that does.
const ACCOUNTING: [&str; 11] = [
    "self.drops.",
    "dropped_frames",
    "self.dropped[",
    "self.stats.",
    "self.discarded +=",
    ".add(&",
    "census",
    "self.base +=",
    "*lost +=",
    "ended.push(",
    "Released::of_",
];

/// Where what a registered removal takes is counted, or handed to what counts it: the text `by` of
/// the crate-qualified `file`, which holds it once outside its tests; or, of a text it holds several
/// times, the one in the function `item` (`name`, or `Type::name` for the one in an `impl` of
/// `Type`), which is there once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// The crate-qualified file.
    pub file: &'static str,
    /// The function, where the text alone does not say which.
    pub item: Option<&'static str>,
    /// The text of the line that counts.
    pub by: &'static str,
}

/// The one place of `file` that holds `by`.
pub const fn at(file: &'static str, by: &'static str) -> Counted {
    Counted {
        file,
        item: None,
        by,
    }
}

/// The `by` in the function `item` of `file`, which holds others.
pub const fn within(file: &'static str, item: &'static str, by: &'static str) -> Counted {
    Counted {
        file,
        item: Some(item),
        by,
    }
}

/// A registered removal: the crate-qualified file, the exact stripped source line, where what it
/// takes is counted, and why.
pub type Allowed = (&'static str, &'static str, Counted, &'static str);

/// What the removal a line names does with what it takes, read from the statement the line is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// No removal of a standard collection: a `drain` handed something other than a range, a
    /// `drain()` that is awaited, or a `pop` given an argument, each a method of its own.
    NotARemoval,
    /// The value taken out is bound to a name read after it, matched, returned, passed on or
    /// tested, so nothing is dropped here.
    Used,
    /// The value taken out is dropped, or the removal (`retain`) hands nothing back.
    Dropped,
}

/// The index of the bracket that closes the one opening at `open` in `text`, string and
/// character literals skipped.
fn closing(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (lead, shut) = match bytes.get(open)? {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\'' if bytes.get(i + 2) == Some(&b'\'') => i += 2,
            b'\'' if bytes.get(i + 1) == Some(&b'\\') => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\'' {
                    i += 1;
                }
            }
            c if c == lead => depth += 1,
            c if c == shut => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `before` with the receiver of the call it ends at taken off its end: names, fields, paths,
/// indexes and the groups of calls.
fn without_receiver(before: &str) -> &str {
    let mut end = before.len();
    loop {
        let head = &before[..end];
        let bytes = head.as_bytes();
        if let Some(&close) = bytes.last().filter(|c| matches!(c, b')' | b']')) {
            let open = if close == b')' { b'(' } else { b'[' };
            let mut depth = 0usize;
            let mut at = None;
            for k in (0..bytes.len()).rev() {
                if bytes[k] == close {
                    depth += 1;
                } else if bytes[k] == open {
                    depth -= 1;
                    if depth == 0 {
                        at = Some(k);
                        break;
                    }
                }
            }
            match at {
                Some(k) => {
                    end = k;
                    continue;
                }
                None => return head,
            }
        }
        let kept = head
            .trim_end_matches(|c: char| {
                c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '&' | '*')
            })
            .len();
        if kept == end {
            return head;
        }
        end = kept;
    }
}

/// The text before a trailing `//` comment of a line, string literals read past.
fn code_of(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// Whether `name` stands as a whole word in `text`.
fn names(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(word)
            && !text[at + name.len()..].chars().next().is_some_and(word)
    })
}

static LET_DROPPED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blet\s+_\s*(?::[^=]*)?=$", pyre::NONE));
static LET_NAME: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\blet\s+(?:mut\s+)?([A-Za-z_]\w*)\s*(?::[^=]*)?=$",
        pyre::NONE,
    )
});
/// What a value standing after it is handed to: an assignment, a call, an argument list, a field
/// of a struct expression, an operator, a pattern, a condition or a `match`.
static TAKES: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:[=(,!&|+\-*/<>\[{:]|=>|\b(?:match|return|while|if|in|break))$",
        pyre::NONE,
    )
});

/// What the first removal on line `i` of `lines` does with what it takes.
pub fn taken(lines: &[&str], i: usize) -> Taken {
    let line = code_of(lines[i]);
    let Some(m) = REMOVAL.search(line) else {
        return Taken::NotARemoval;
    };
    let name = m.g(1);
    let open = m.end() - 1;
    let shut = closing(line, open);
    let args = shut.map(|s| py::strip(&line[open + 1..s]));
    let after_call = shut.map_or("", |s| &line[s + 1..]);
    match (name, args) {
        ("drain", Some(args)) if !args.is_empty() && !args.contains("..") => {
            return Taken::NotARemoval
        }
        ("drain", Some("")) if py::lstrip(after_call).starts_with(".await") => {
            return Taken::NotARemoval
        }
        ("pop", Some(args)) if !args.is_empty() => return Taken::NotARemoval,
        ("retain", _) => return Taken::Dropped,
        _ => {}
    }
    if shut.is_none() {
        return Taken::Dropped;
    }
    let mut head = i;
    while head > 0 && py::lstrip(lines[head]).starts_with('.') {
        head -= 1;
    }
    let mut before: Vec<&str> = lines[head..i]
        .iter()
        .map(|l| py::strip(code_of(l)))
        .collect();
    before.push(py::lstrip(&line[..m.start()]));
    let before = before.concat();
    let prefix = py::rstrip(without_receiver(&before));
    if LET_DROPPED.search(prefix).is_some() {
        return Taken::Dropped;
    }
    if let Some(bound) = LET_NAME.search(prefix) {
        let indent = indent_of(lines[head]);
        let read = lines[i + 1..]
            .iter()
            .take_while(|l| py::strip(l).is_empty() || indent_of(l) >= indent)
            .any(|l| names(code_of(l), bound.g(1)));
        return if read { Taken::Used } else { Taken::Dropped };
    }
    if prefix.is_empty() || prefix.ends_with([';', '{', '}']) {
        let mut rest = String::from(after_call);
        for next in &lines[i + 1..] {
            let next = py::lstrip(code_of(next));
            if !(next.starts_with('.') || next.starts_with('?')) {
                break;
            }
            rest.push_str(next);
        }
        return if py::rstrip(&rest).ends_with(';') {
            Taken::Dropped
        } else {
            Taken::Used
        };
    }
    if TAKES.search(prefix).is_some() {
        Taken::Used
    } else {
        Taken::Dropped
    }
}

static TEST_CFG: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^#\[cfg\((?:test|all\((?:[^()]*,\s*)?test\s*(?:,[^()]*(?:\([^()]*\)[^()]*)*)?\))\)\]$",
        pyre::NONE,
    )
});
static MOD_BLOCK: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{", pyre::NONE));

/// Whether `line` is an attribute or a comment, which stand between a `cfg` and its item.
fn attribute_or_comment(line: &str) -> bool {
    let s = py::strip(line);
    s.starts_with("#[") || s.starts_with("//")
}

/// Whether a file of the population is test code by its name: `tests.rs`, `<name>_tests.rs`, or a
/// file under a `tests` directory.
pub fn test_file(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    base == "tests.rs" || base.ends_with("_tests.rs") || path.contains("/tests/")
}

/// The 0-based indexes of the lines of `lines` inside a module compiled only for tests
/// (`#[cfg(test)]`, or an `all` that holds `test`), which hold no captured evidence.
pub fn test_lines(lines: &[&str]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    let mut k = 0;
    while k < lines.len() {
        if !TEST_CFG.is_match(py::strip(lines[k])) {
            k += 1;
            continue;
        }
        let mut item = k + 1;
        while lines.get(item).copied().is_some_and(attribute_or_comment) {
            item += 1;
        }
        if item < lines.len() && MOD_BLOCK.is_match(py::strip(lines[item])) {
            let text = lines[item..].join("\n");
            if let Some(end) = text.find('{').and_then(|open| closing(&text, open)) {
                let last = item + text[..end].matches('\n').count();
                out.extend(item..=last);
                k = last + 1;
                continue;
            }
        }
        k = item;
    }
    out
}

/// The bodies of the functions `item` names in `text`.
fn bodies<'t>(text: &'t str, item: &str) -> Vec<&'t str> {
    let (within, name) = match item.split_once("::") {
        Some((ty, name)) => (Some(ty), name),
        None => (None, item),
    };
    let fun = Re::new(
        &format!(r"\bfn\s+{}\s*[<(]", pyre::escape(name)),
        pyre::NONE,
    );
    let blocks: Vec<(usize, usize)> = match within {
        None => vec![(0, text.len())],
        Some(ty) => {
            let header = Re::new(
                &format!(r"^\s*impl\b[^{{;]*\b{}\b[^{{;]*\{{", pyre::escape(ty)),
                pyre::M,
            );
            header
                .finditer(text)
                .into_iter()
                .filter_map(|h| closing(text, h.end() - 1).map(|end| (h.start(), end)))
                .collect()
        }
    };
    let mut out = Vec::new();
    for (from, to) in blocks {
        for f in fun.finditer(&text[from..to]) {
            let at = from + f.end();
            if let Some(open) = text[at..].find('{').map(|o| at + o) {
                if let Some(end) = closing(text, open) {
                    out.push(&text[open..=end]);
                }
            }
        }
    }
    out
}

/// The crate-relative path of a crate-qualified name: `<crate>/<path>` is `crates/<crate>/src/<path>`.
fn source_path(qualified: &str) -> String {
    match qualified.split_once('/') {
        Some((krate, rest)) => format!("crates/{krate}/src/{rest}"),
        None => qualified.to_string(),
    }
}

/// How many lines of `text` outside its tests hold `by` in their code.
fn places(text: &str, by: &str) -> usize {
    let lines = py::splitlines(text);
    let mut held: Vec<usize> = (lines.iter().enumerate())
        .filter(|(_, line)| line.contains(by) && code_of(line).contains(by))
        .map(|(k, _)| k)
        .collect();
    if !held.is_empty() {
        let tests = test_lines(&lines);
        held.retain(|k| !tests.contains(k));
    }
    held.len()
}

/// Why the count a row names is not where it says, or nothing when it is.
pub fn unheld(corpus: &Corpus, counted: &Counted) -> Option<String> {
    let Counted { file, item, by } = counted;
    let path = source_path(file);
    let Ok(Some(bytes)) = corpus.read(&path) else {
        return Some(format!("{file} is not in the tree"));
    };
    let text = py::universal_newlines(&String::from_utf8_lossy(bytes));
    let Some(item) = item else {
        return match places(&text, by) {
            0 => Some(format!("{file} does not hold `{by}`")),
            1 => None,
            n => Some(format!(
                "{file} holds `{by}` in {n} places; name the function"
            )),
        };
    };
    match bodies(&text, item).as_slice() {
        [] => Some(format!("{file} defines no {item}")),
        [body] => {
            let code: Vec<&str> = py::splitlines(body).into_iter().map(code_of).collect();
            (!code.join("\n").contains(by)).then(|| format!("{file} {item} does not hold `{by}`"))
        }
        more => Some(format!(
            "{file} defines {} {item} functions; name it by its type",
            more.len()
        )),
    }
}

/// The removals that drop what they take with nothing in their window counting it: each names
/// where what it takes is counted, and why.
pub const ALLOWED: &[Allowed] = &[
    (
        "wz-capture/exit.rs",
        "self.stamps.remove(idx);",
        at("wz-capture/exit.rs", "Exiting(Some(flow))"),
        "A flow leaving the flow table takes its revision stamps with it (round 4874): the stamps say when that row was born and last changed, and the row itself leaves beside them as the `Exiting` its caller must retire. The stamps are bookkeeping of the row, not evidence read from a capture.",
    ),
    (
        "wz-capture/moved_rows.rs",
        "self.gone.retain(|went| {",
        at("wz-capture/moved_rows.rs", "*horizon = (*horizon).max(went.change_seq)"),
        "The since-memory of a table lets go of a gone row once a consumer at a cursor past its change sequence has been told of it, or once the whole table is written (round 4874); `horizon` advances to every sequence let go, so a cursor below it is answered with the whole table.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "let _ = self.kept.remove(&number);",
        at("wz-capture/transfer_ledger.rs", "self.let_go += 1"),
        "The transfer ledger keeps a bounded number of transfers and lets go of the one least lately heard of: the next line counts it in `let_go`, which the transfers document states, and the messages themselves stay on their rows.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "let _ = self.current.remove(&key);",
        within("wz-capture/transfer_ledger.rs", "TransferLedger::make_room", "taken.ended.extend(gone)"),
        "The name of the transfer in the entry above, let go with it so a later message of that id begins another; the pieces it had not joined are ended beside the removal and reported as `ended_transfers`.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "peer.pending.pop_front();",
        at("wz-capture/tcp_facts.rs", "peer.gaps_more += 1"),
        "A direction's small segment leaves the queue of segments awaiting their acknowledgement when an acknowledgement covers it (round 4535): it was queued only to time that answer, and the gap is kept in `gaps` or counted in `gaps_more` beside the removal. Two answers give no gap: an acknowledgement stamped before its segment, a capture clock that stepped back, and an acknowledging packet the capture gave no time; neither is a time of the connection.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "self.resent.pop_front();",
        at("wz-capture/tcp_facts.rs", "self.retransmits[kind.index()] += 1"),
        "A direction remembers its last RESENT_HELD retransmissions only so a D-SACK can mark the one it names; the oldest leaves when a new one comes. The retransmission itself is counted in `retransmits` and kept in `events` or counted in `more` beside the removal, so nothing read from the capture goes; a D-SACK naming a retransmission older than those marks nothing, as the module doc states.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "self.sent.pop_front();",
        at("wz-capture/tcp_facts.rs", "since(h.first_sent(s.seq))"),
        "A direction remembers the first transmissions of its last SENT_HELD unacknowledged segments only to time a resend of them: a segment leaves when the peer acknowledges it, and the oldest when a new one comes. Neither is evidence read from the capture; a resend of data no longer remembered is untimed (`since_sent_ns` None), so it is neither a probe nor early, as the module doc states.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.closed.remove(&key);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "The segment chain lets go of what a query's final closed, kept for the rows a ceiling has taken from the front of its list (round 4485), on the reason of the `judged` entry below: the row is no longer held, so no later document can read it again, and the transfers it ended were written as `ended_transfers` when the row was written.",
    ),
    (
        "wz-capture/tls.rs",
        "self.spans.drain(..cut);",
        at("wz-capture/lib.rs", "summary.frames += self.frames.len() - before"),
        "A continuing decryption pass lets go of the record coordinates of plaintext its session has already framed (round 4486): every message framed from it was mapped to its record when it was framed, and the records and the plaintext are untouched. The three lists are one mapping, cut together.",
    ),
    (
        "wz-capture/tls.rs",
        "self.ends.drain(..cut.min(self.ends.len()));",
        at("wz-capture/lib.rs", "summary.frames += self.frames.len() - before"),
        "The second list of the mapping in the entry above, cut with it.",
    ),
    (
        "wz-capture/tls.rs",
        "self.instants.drain(..cut.min(self.instants.len()));",
        at("wz-capture/lib.rs", "summary.frames += self.frames.len() - before"),
        "The third list of the mapping in the entries above, cut with them.",
    ),
    (
        "wz-capture/tls_handshake.rs",
        "self.held[layer][d].drain(..4 + len);",
        at("wz-capture/tls_handshake.rs", "held[4..4 + len].to_vec()"),
        "A whole handshake message leaving the bytes held until it was whole: it was copied into the body the next line parses, so nothing leaves unread. Bytes that overflow the bound are a separate site, counted as `overflowed` for that direction.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.judged.remove(&key);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "The segment chain lets go of the verdict it kept for each piece of a row a ceiling has taken from the front of its list: the row is no longer held, so no later document can write it again, and the pieces themselves were judged and reported when the row was written. Nothing a call can still ask for is lost.",
    ),
    (
        "wz-capture/field_values.rs",
        "copy.held.retain(|h| {",
        at("wz-capture/field_values.rs", "render(&reading,"),
        "The values door gives up, in its fold and in each copy kept below it, the payloads of the rows a caller's cursor has passed: they were written to that caller under an earlier cursor, and the capture's own evidence (the rows, the census) is untouched. A cursor below the one last asked begins the walk again, so nothing a later call can ask for is lost.",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.entries.pop_front();",
        at("wz-session-core/passive_messages.rs", "frame: Some(frame)"),
        "Open-debt item 924, step 4b — the STORAGE under the door: the oldest row's index entry leaves with the row, which `Index::pop_front` read again (or took whole) and hands to `discard_oldest`'s receipt",
    ),
    (
        "wz-capture/plaintext.rs",
        "let _ = self.pieces.pop_front();",
        within("wz-capture/lib.rs", "QuicStreamDissection::release_carried_before", "Released::of_plaintext("),
        "Open-debt item 924, D8 — a recovered QUIC stream's kept plaintext before the oldest message the list still holds: the messages that stood there were discarded through `discard_oldest` and counted in `drops.frames`, and no held message reads these bytes",
    ),
    (
        "wz-capture/e2e_plane.rs",
        "let _ = self.ending.remove(&(at, last, number));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "Open-debt item 924, D9 — a transfer the ledger let go of, named in `ending` by the row of its last kept judgement, leaves when a front trim takes that row (`E2eJudgements::forget_before`): the rows are gone and counted where they went, and the transfer's start is read only for its kept judgements, none of which is left",
    ),
    (
        "wz-capture/e2e_plane.rs",
        "self.begun.remove(&number);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "Where the transfer of the entry above began, let go with it: the ledger no longer keeps the transfer, its rows were taken by the trim and counted where they went, and no kept judgement reads it",
    ),
    (
        "wz-capture/segment_chain.rs",
        "self.begun.retain(|part, _| kept.contains(part));",
        at("wz-app-frame/segment_chain.rs", "gone.ended(ending)"),
        "The segment chain keeps where each transfer the ledger keeps began, beside the ledger; past a multiple of the streams it lets go of those the ledger no longer keeps. A transfer leaves the ledger through `SegmentLedger::let_go`, which answers the one it ended as `Ended` for the rows to report, so the start of a transfer no piece can join any more is all that goes",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.log.pop_front();",
        at("wz-session-core/passive_messages.rs", "frame: Some(frame)"),
        "Open-debt item 924, D9 — the chain fact of the row the door is taking (`ChainRows::release_through`): the row itself leaves in the `#[must_use] Discarded` receipt, and the fact is what the fold decided for that row and is read for no other. The same line is the ended-chain list's (`EndedChains::release_through`): an ended chain is kept until the last of its rows leaves by that door, and is read for those rows only",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.suffixes.remove(&number);",
        at("wz-session-core/passive_messages.rs", "frame: Some(frame)"),
        "the key expression suffix an ended chain carried, let go with the chain (`EndedChains::release_through`, the entry above): it is read for that chain's rows only, and they have left by the door",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.wire_ends.remove(&row.end_key());",
        at("wz-session-core/passive_messages.rs", "self.held.insert(key, frame)"),
        "Open-debt item 924, step 4c — the wire end of a unit a layer below framed or decrypted, let go with the unit's last row (that row leaves in the `#[must_use] Discarded` receipt with the end in its frame) or when the unit's rows are kept whole (the end is in their frames); no row still held reads it",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.spans.remove(&row.end_key());",
        at("wz-session-core/passive_messages.rs", "self.kept.insert("),
        "Open-debt item 924, step 5 — the stretches of the stream a unit joined out of several (a fragmented WebSocket message) is read from, let go with the unit's last row (that row leaves in the `#[must_use] Discarded` receipt after the unit was read once more for it) or when the list takes a copy of the unit's bytes (read from them before this line); no row still held reads them",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.sparse.remove(&key);",
        at("wz-session-core/passive_messages.rs", "self.held.insert(key, frame)"),
        "Open-debt item 924, step 4b — a row turned from an entry into a frame kept whole: its facts are in the frame now, read from it, and the row itself stays in the list",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.fates.remove(&key);",
        at("wz-session-core/passive_messages.rs", "self.held.insert(key, frame)"),
        "Open-debt item 924, step 5 — the fragment fate of a row turned from an entry into a frame kept whole, which is the line above for the fate: the frame carries what the fate said, and the row itself stays in the list",
    ),
    (
        "wz-capture/digest_column.rs",
        "self.chunks.pop_front();",
        within("wz-capture/digest_column.rs", "DigestColumn::retain", "self.len -= 1"),
        "Open-debt item 924, step 5 — the storage under `retain`: a chunk none of whose rows is held is given back, after `retain` dropped the digests of rows the handle no longer holds (a change detector for each, counted as lost by the handle when the row was taken)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.frames.drain(..skip.min(self.frames.len()));",
        at("wz-session-core/passive_messages.rs", "self.next = k.saturating_add(1)"),
        "Open-debt item 924, step 4b — records of a unit READ AGAIN for one reader, that it passed over: a copy this read made, never the list's rows, which stay as they are",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "self.chunks.remove(0);",
        at("wz-session-core/chunk_log.rs", "if first.is_empty()"),
        "Open-debt item 924 — drops an EMPTY chunk: the branch is taken only when the row taken above left the first chunk with nothing in it, so no row goes with it (one pointer per held chunk moves)",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.runs.pop_front();",
        at("wz-capture/tcp.rs", "self.discarded += cut"),
        "Open-debt item 924, step 3 — the run-map entries of bytes a trim has just discarded, which can no longer be attributed (`origin_of_offset` answers `None` before `retained_from`). The bytes are what the trim returns and every caller counts in `DissectionDrops::stream_bytes`; the entries only located them",
    ),
    (
        "wz-capture/fields_json.rs",
        "self.checkpoints.pop_front();",
        at("wz-capture/fields_json.rs", "chunk.checked_sub(resume.first_chunk)"),
        "a checkpoint of the container walk given up because no message the dissection still holds names a packet in its chunk. A checkpoint is an INDEX into the capture bytes the caller holds, rebuilt by walking them again, and not a copy of anything captured; what a packet in a chunk given up would have said is read as absent, the answer for a packet nobody names",
    ),
    (
        "wz-capture/exit.rs",
        "self.positions.remove(&flow.key());",
        at("wz-capture/exit.rs", "Exiting(Some(flow))"),
        "The table's key index lets go of the position of the flow the door above just took out (round 4487). The index is a lookup over the rows and holds no evidence; the flow itself leaves as the `Exiting` the caller must retire",
    ),
    (
        "wz-capture/lib.rs",
        "self.askers.drain(..cut);",
        at("wz-capture/lib.rs", "self.drops.scout_askers += evicted"),
        "returns the count to its caller, which adds it to `drops.scout_askers` (lib.rs:3313). The accounting is one frame up because the bound is enforced by a helper that owns no counters",
    ),
    (
        "wz-session-core/column_log.rs",
        "self.chunks.pop_front();",
        within("wz-session-core/column_log.rs", "ColumnLog::pop_front", "Some(row)"),
        "Open-debt item 924, D10 — drops an EMPTY chunk: the branch is taken only when the row returned above was the last the first chunk held, so no row goes with it",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.log.pop_front();",
        at("wz-capture/tcp.rs", "self.discarded += cut"),
        "Open-debt item 924, D10 — `RunMap::pop_front`, the storage under the release above: the run is read first and handed back to the caller (`let run = self.get(0)?` ... `Some(run)`), so this drops the packed copy of a value the function returns",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.skipped.pop_front();",
        at("wz-capture/tcp.rs", "self.discarded += cut"),
        "Open-debt item 924, D10 — the overlap of the run `RunMap::pop_front` has just released, which the run it hands back already carries (`segment_offset`)",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.vouched.pop_front();",
        at("wz-capture/tcp.rs", "self.discarded += cut"),
        "Model 5 (`docs/flow-zenoh-verdict.md` §6.10) — `RunMap::pop_front`: an integrity boundary that no held run begins at or after any more, the entry in force at the new first run kept; it says how far bytes the map no longer holds were vouched for, and no reader can ask about those bytes (`integrity_of` answers `None` for them)",
    ),
    (
        "wz-capture/fields_json.rs",
        "memory.digests.retain(|seq| seq_in_ranges(&ranges, seq));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the digests of rows the handle no longer HOLDS, given up so the memory follows the handle's size. A digest is a change detector for a row a consumer holds, and a row a ceiling took was counted as lost by the handle when it was taken; no capture evidence is in the map",
    ),
    (
        "wz-capi-dissect/live.rs",
        "mark.runs.pop_front();",
        at("wz-capi-dissect/live.rs", "*lost += first_held - mark.drained"),
        "a run of ROW SEQUENCE NUMBERS leaving a list's watermark because every message it numbered has been trimmed away. A run maps a produced-index to the number a row was issued under and holds nothing captured; the messages it named were counted as lost when the ceiling took them (`*lost +=` in `advance`, whose `first_held` is what this compares against), so the only thing removed here is the bookkeeping for rows that no longer exist",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.row_verdicts.retain(keep);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the exchange plane's verdict of each row no list holds any more (`forget_rows`); the row was counted as lost when the ceiling took it, and an exchange still open stays whatever row its request was in",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.closings.retain(|(row, _)| keep(row));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the close each row no list holds any more said (`forget_rows`, the entry above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.answers.retain(|(row, _)| keep(row));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the answer each row no list holds any more carried (`forget_rows`, the entries above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/exchange.rs",
        "self.open.retain(|_, exchange| keep(&exchange.row));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "an exchange still open whose request's row no list holds any more (`forget_open`); the row was counted as lost when the ceiling took it, and a final that closes the exchange later names no request, as it would to a walk that began at the oldest row held",
    ),
    (
        "wz-capture/agg.rs",
        "table.retain(|_, history| {",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "a key id that names nothing now and named nothing for any row still held (`KeyexprSpaces::forget_unread`): what it named was read by rows a ceiling took, and each was counted as lost when it was. An id that names something stays",
    ),
    (
        "wz-capture/ordered_fold.rs",
        "cuts.remove(1);",
        at("wz-capture/ordered_fold.rs", "stats.messages_folded += F::PLANES"),
        "a PLACE a copy of the fold would have been left at, past the number of copies kept. It holds nothing read from the capture: a message that arrives there goes on from an older copy, or from the first message, and what is folded again is counted in `messages_folded`",
    ),
    (
        "wz-capture/ordered_fold.rs",
        "kept.remove(1);",
        at("wz-capture/ordered_fold.rs", "stats.messages_folded += F::PLANES"),
        "a COPY of the fold past the number kept (the entry above, for the copies made): the fold it was copied from holds all it held, and the messages stay on their lists to be folded again",
    ),
    (
        "wz-capture/row_plane.rs",
        "self.rows.retain(keep);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the row plane's verdicts of the rows no list holds any more (`forget_rows`); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/selection_json.rs",
        ".retain(|seq| crate::fields_json::seq_in_ranges(&ranges, seq));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the word the selection door said of each row the handle no longer HOLDS, given up so the memory follows the handle's size, as the digests are (`fields_json.rs`'s entry). The row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/overlay_map.rs",
        "Arc::make_mut(&mut self.base).retain(|k, _| keep(k));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the map's own `retain`, a primitive: its callers' `keep` is what decides, and they are the `forget_rows` sites registered above with their reasons",
    ),
    (
        "wz-capture/overlay_map.rs",
        "self.delta.retain(|k, _| keep(k));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the map's own `retain`, a primitive (the entry above), for its second layer",
    ),
    (
        "wz-capture/overlay_map.rs",
        "let _ = Arc::make_mut(&mut self.base).remove(key);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the map's own `remove`, a primitive: its one caller is the `begun` site of `e2e_plane.rs` registered above with its reason",
    ),
    (
        "wz-capture/overlay_map.rs",
        "let _ = self.delta.remove(key);",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the map's own `remove`, a primitive (the entry above), for its second layer",
    ),
    (
        "wz-capture/verdict_column.rs",
        "self.delta.retain(|key, _| keep(key));",
        within("wz-capture/lib.rs", "Dissection::enforce_total_frames", "self.drops.frames += 1"),
        "the column's own `retain`, a primitive: its callers' `keep` is what decides, and they are the `forget_rows` sites registered above",
    ),
    (
        "wz-capture/word_column.rs",
        "self.chunks.pop_front();",
        within("wz-capture/word_column.rs", "WordColumn::retain", "len -= 1"),
        "the storage under `retain`: a chunk none of whose rows is held is given back, after `retain` gave up the words of rows the handle no longer holds, as `digest_column.rs`'s chunks are",
    ),
    (
        "wz-capture/lib.rs",
        "let _ = self.log.pop_front();",
        within("wz-capture/lib.rs", "QuicStreamDissection::release_carried_before", "Released::of_plaintext("),
        "a QUIC stream's run map from plaintext offset to the packet that carried it: bookkeeping of where bytes came from, let go of only behind the oldest message the stream still holds, so no held message loses its place; the messages a release takes are counted where the release counts them",
    ),
    (
        "wz-capture/ip_facts.rs",
        "let _ = self.runs.pop_front();",
        within("wz-capture/lib.rs", "FlowDissection::release_before_packet", "Released::of_messages(released)"),
        "a flow direction's stretches of packets read off one interface: bookkeeping of which interface each packet came in on, let go of only for the packets before the oldest one a held message or datagram came in (`release_interfaces_before`), so no held row loses the interface its first byte names; the messages and bytes the same release takes are counted where the release counts them (`Released`)",
    ),
    (
        "wz-capture/packet_floor.rs",
        "let _ = self.below.pop_front();",
        at("wz-capture/tcp.rs", "self.discarded += cut"),
        "the packet of an out-of-order stretch a run map holds, kept only to name the oldest packet the map still reads from; it leaves when the map lets go of the stretch, whose bytes the trim that released them counts, so no held byte loses the packet it came in",
    ),
];

/// The number of leading whitespace characters of `line`.
fn indent_of(line: &str) -> usize {
    line.chars().count() - py::lstrip(line).chars().count()
}

/// `<crate>/<path under its src>` of a path under `crates/`.
fn qualified_name(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    let mut name = vec![parts[0]];
    name.extend(parts.iter().skip(2));
    name.join("/")
}

/// (line number, stripped line, window) of every removal in `text`: the window is the
/// removal's own block, its comments left out.
pub fn windows(text: &str) -> Vec<(usize, String, String)> {
    let lines = py::splitlines(text);
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let stripped = py::strip(line);
        if stripped.starts_with("//") {
            continue;
        }
        if !REMOVAL.is_match(line) {
            continue;
        }
        let mut own = indent_of(line);
        let mut j = i;
        while j > 0 && py::strip(lines[j]).starts_with('.') {
            j -= 1;
        }
        own = own.min(indent_of(lines[j]));
        let mut lo = i;
        while lo > 0 && indent_of(lines[lo - 1]) >= own && !py::strip(lines[lo - 1]).is_empty() {
            lo -= 1;
        }
        let mut hi = i + 1;
        while hi < lines.len() && (py::strip(lines[hi]).is_empty() || indent_of(lines[hi]) >= own) {
            hi += 1;
        }
        let code: Vec<&str> = lines[lo..hi]
            .iter()
            .filter(|ln| !py::strip(ln).starts_with("//"))
            .map(|ln| ln.find("//").map_or(*ln, |at| &ln[..at]))
            .collect();
        out.push((i + 1, stripped.to_string(), code.join("\n")));
    }
    out
}

/// What one reading of the population found.
#[derive(Debug, Default, PartialEq, Eq)]
struct Judged {
    /// The removals that drop what they take with nothing accounting for it.
    findings: Vec<String>,
    /// The registered rows no removal that drops what it takes stands at.
    stale: Vec<String>,
    /// The registered rows whose count is not where they say, and why.
    unheld: Vec<String>,
    /// The removals read outside test code.
    total: usize,
}

/// The findings over `paths`, and the stale entries and unheld counts of the rows that name a file
/// `asked` holds of, as the site or as where the count is.
fn judge(
    corpus: &Corpus,
    paths: &[String],
    allowed: &[Allowed],
    asked: &dyn Fn(&str) -> bool,
) -> Judged {
    let mut judged = Judged::default();
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    for path in paths {
        if test_file(path) {
            continue;
        }
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let text = py::universal_newlines(text);
        let lines = py::splitlines(&text);
        let tests = test_lines(&lines);
        let qualified = qualified_name(path);
        for (line_no, stripped, window) in windows(&text) {
            if tests.contains(&(line_no - 1)) {
                continue;
            }
            judged.total += 1;
            if taken(&lines, line_no - 1) != Taken::Dropped {
                continue;
            }
            if let Some((f, l, _, _)) = allowed
                .iter()
                .find(|(f, l, _, _)| *f == qualified && *l == stripped)
            {
                seen.insert((*f, *l));
                continue;
            }
            if ACCOUNTING.iter().any(|token| window.contains(token)) {
                continue;
            }
            judged
                .findings
                .push(format!("{qualified}:{line_no}: {stripped}"));
        }
    }
    judged.stale = allowed
        .iter()
        .filter(|(f, l, _, _)| asked(&source_path(f)) && !seen.contains(&(*f, *l)))
        .map(|(f, l, _, _)| format!("{f}: {l}"))
        .collect();
    judged.unheld = allowed
        .iter()
        .filter(|(_, _, counted, _)| asked(&source_path(counted.file)))
        .filter_map(|(f, l, counted, _)| {
            unheld(corpus, counted).map(|why| format!("{f}: {l}: {why}"))
        })
        .collect();
    judged
}

/// Every `.rs` file under the scanned directories and every named file, in path order.
fn population(corpus: &Corpus) -> Vec<String> {
    let globs = SRCS.map(|dir| format!("{dir}/**/*.rs"));
    let globs = Vec::from_iter(globs.iter().map(String::as_str).chain(SRC_FILES));
    corpus
        .files_in(&globs)
        .map(|f| f.path())
        .filter(|p| {
            (p.ends_with(".rs") && SRCS.iter().any(|d| p.starts_with(&format!("{d}/"))))
                || SRC_FILES.contains(p)
        })
        .map(str::to_string)
        .collect()
}

/// The path of this file, whose rows every file of the population is held to.
const OWN: &str = "tools/wz-verify/wz-verify/src/gates/discard_site_lint.rs";

/// What `allowed` and the moved files say of each other: the removals of a moved file, the rows
/// registered in one and the rows whose count is in one. Every file where this gate's rows moved.
fn changed(corpus: &Corpus, moved: &Moved, allowed: &[Allowed]) -> Vec<Found> {
    let all = moved.paths.contains(OWN);
    let asked = |path: &str| all || moved.paths.contains(path);
    let paths: Vec<String> = population(corpus)
        .into_iter()
        .filter(|p| asked(p))
        .collect();
    let judged = judge(corpus, &paths, allowed, &asked);
    let gone = SRC_FILES
        .iter()
        .filter(|file| asked(file) && corpus.file(file).is_none())
        .map(|file| format!("{file}: not readable, and the scan names it"));
    judged
        .findings
        .into_iter()
        .map(|f| format!("{f}: removed with nothing accounting for it"))
        .chain(
            judged
                .stale
                .into_iter()
                .map(|s| format!("{s}: registered, and drops nothing")),
        )
        .chain(judged.unheld)
        .chain(gone)
        .map(Found::at_line)
        .collect()
}

/// The gate.
pub struct DiscardSite;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DiscardSite;

impl Gate for DiscardSite {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify discard_site_lint")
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
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("discard-site: {e}")),
        };
        let root = cx.root();
        let mut missing: Vec<String> = SRCS
            .iter()
            .filter(|d| corpus.under(d).is_empty())
            .map(|d| root.join(d).display().to_string())
            .collect();
        missing.extend(
            SRC_FILES
                .iter()
                .filter(|f| corpus.file(f).is_none())
                .map(|f| root.join(f).display().to_string()),
        );
        if !missing.is_empty() {
            let mut report = Report::refused(format!(
                "discard-site: not readable: {}",
                py_str_list(&missing)
            ));
            report.code = 2;
            return report;
        }
        let judged = judge(corpus, &population(corpus), ALLOWED, &|_| true);
        let mut report = Report::default();
        if !judged.findings.is_empty() || !judged.stale.is_empty() || !judged.unheld.is_empty() {
            report.code = 1;
            if !judged.findings.is_empty() {
                report.err("discard-site FAIL: evidence removed with nothing accounting for it. Count what was dropped beside the removal, use what it takes, or register the site in ALLOWED with where it is counted and why:");
                for f in &judged.findings {
                    report.err(format!("  {f}"));
                }
            }
            if !judged.stale.is_empty() {
                report.err("discard-site FAIL: registered sites that no longer drop what they take -- remove them, or the list is excusing nothing:");
                for s in &judged.stale {
                    report.err(format!("  {s}"));
                }
            }
            if !judged.unheld.is_empty() {
                report.err("discard-site FAIL: a registered site's count is not where it says:");
                for s in &judged.unheld {
                    report.err(format!("  {s}"));
                }
            }
            return report;
        }
        report.out(format!(
            "discard-site OK: {} removal site(s) across {} crate(s) and {} named file(s), {} registered with where they are counted",
            judged.total,
            SRCS.len(),
            SRC_FILES.len(),
            ALLOWED.len()
        ));
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|path| {
            path == OWN
                || SRC_FILES.contains(&path.as_str())
                || SRCS.iter().any(|dir| path.starts_with(&format!("{dir}/")))
                || ALLOWED
                    .iter()
                    .any(|(_, _, counted, _)| source_path(counted.file) == *path)
        });
        asked.then(|| Ok(changed(tree, moved, ALLOWED)))
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "discard_site_lint");
    }

    #[test]
    fn discard_site_lint_window_is_the_removals_own_block() {
        let text = "fn f() {\n    if a {\n        flow.frames.drain(..cut);\n    }\n    if b {\n        self.drops.frames += 1;\n    }\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 3);
        assert_eq!(found[0].1, "flow.frames.drain(..cut);");
        assert!(!found[0].2.contains("self.drops."));
    }

    #[test]
    fn discard_site_lint_a_comment_is_not_accounting() {
        let text = "fn f() {\n    // censused BEFORE the drain\n    flow.frames.drain(..cut); // census\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert!(!found[0].2.contains("census"));
    }

    #[test]
    fn discard_site_lint_a_chain_continuation_is_measured_from_its_statement() {
        let text = "fn f() {\n    let n = list\n        .retain(|x| x.keep());\n    self.drops.n += n;\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert!(found[0].2.contains("self.drops."));
    }

    /// What the first removal of `src` does with what it takes.
    fn taken_of(src: &str) -> Taken {
        let lines = py::splitlines(src);
        let i = lines
            .iter()
            .position(|l| REMOVAL.is_match(l))
            .expect("the source holds a removal");
        taken(&lines, i)
    }

    #[test]
    fn discard_site_lint_a_value_handed_on_is_used() {
        for src in [
            "fn f() {\n    let x = v.pop();\n    keep(x);\n}\n",
            "fn f() {\n    while let Some(x) = v.pop() {\n        keep(x);\n    }\n}\n",
            "fn f() {\n    match v.pop() {\n        _ => {}\n    }\n}\n",
            "fn f() {\n    out.extend(v.drain(..));\n}\n",
            "fn f() {\n    assert!(v.remove(&k).is_some());\n}\n",
            "fn f() -> Option<u8> {\n    v.pop()\n}\n",
            "fn f() -> Option<u8> {\n    Some(v.swap_remove(i).1)\n}\n",
            "fn f() -> S {\n    S {\n        size: sizes\n            .remove(&idx)\n            .unwrap_or(0),\n    }\n}\n",
        ] {
            assert_eq!(taken_of(src), Taken::Used, "{src}");
        }
    }

    #[test]
    fn discard_site_lint_a_value_let_go_of_is_dropped() {
        for src in [
            "fn f() {\n    let _ = v.pop();\n}\n",
            "fn f() {\n    v.pop();\n}\n",
            "fn f() -> Option<()> {\n    v.pop()?;\n    None\n}\n",
            "fn f() {\n    let x = v.pop();\n    other();\n}\n",
            "fn f() {\n    v.drain(..cut);\n}\n",
            "fn f() {\n    v.retain(|x| keep(x));\n}\n",
            "fn f() {\n    let n = v.retain(|x| keep(x));\n    use_it(n);\n}\n",
            "fn f() {\n    v.pop().unwrap();\n}\n",
            "fn f() {\n    v\n        .pop()\n        .unwrap();\n}\n",
        ] {
            assert_eq!(taken_of(src), Taken::Dropped, "{src}");
        }
    }

    #[test]
    fn discard_site_lint_a_method_of_its_own_is_no_removal_and_its_namesake_is() {
        for (own, namesake) in [
            ("reader.drain(&mut buf);", "v.drain(..);"),
            ("sink.drain().await;", "m.drain();"),
            ("stack.pop(mark);", "v.pop();"),
        ] {
            let src = |line: &str| format!("fn f() {{\n    {line}\n}}\n");
            assert_eq!(taken_of(&src(own)), Taken::NotARemoval, "{own}");
            assert_eq!(taken_of(&src(namesake)), Taken::Dropped, "{namesake}");
        }
    }

    #[test]
    fn discard_site_lint_test_modules_are_not_read_and_others_are() {
        let src = "#[cfg(test)]\nmod tests {\n    fn t() {\n        v.pop();\n    }\n}\nfn f() {\n    w.pop();\n}\n";
        let lines = py::splitlines(src);
        assert_eq!(test_lines(&lines), (1..=5).collect::<BTreeSet<_>>());
        let all = "#[cfg(all(test, feature = \"x\"))]\n// why\nmod more {\n    v.pop();\n}\n";
        assert_eq!(
            test_lines(&py::splitlines(all)),
            (2..=4).collect::<BTreeSet<_>>()
        );
        let not = "#[cfg(not(test))]\nmod real {\n    v.pop();\n}\n";
        assert!(test_lines(&py::splitlines(not)).is_empty());
        let item = "#[cfg(test)]\nfn helper() {\n    v.pop();\n}\n";
        assert!(test_lines(&py::splitlines(item)).is_empty());
    }

    #[test]
    fn discard_site_lint_test_files_are_named_as_tests() {
        assert!(test_file("crates/wz-capture/src/tests.rs"));
        assert!(test_file("crates/wz-capture/src/a_tests.rs"));
        assert!(test_file("crates/wz-capi-dissect/src/tests/x.rs"));
        assert!(!test_file("crates/wz-capture/src/contests.rs"));
        assert!(!test_file("crates/wz-capture/src/testsuite.rs"));
    }

    #[test]
    fn discard_site_lint_a_count_is_held_only_where_it_says() {
        let corpus = Corpus::in_memory([(
            "crates/wz-capture/src/c.rs",
            "impl A {\n    fn go(&mut self) {\n        self.lost += 1; // dropped\n    }\n}\nimpl B {\n    fn go(&mut self) {\n        // self.lost += 1;\n    }\n}\nfn one() {\n    self.lost += 1;\n}\n",
        )]);
        assert_eq!(
            unheld(&corpus, &within("wz-capture/c.rs", "one", "self.lost += 1")),
            None
        );
        assert_eq!(
            unheld(
                &corpus,
                &within("wz-capture/c.rs", "A::go", "self.lost += 1")
            ),
            None
        );
        // Red if a text named with no function must be in one the row knows, or may be any of several.
        let once = Corpus::in_memory([(
            "crates/wz-capture/src/c.rs",
            "fn renamed() {\n    self.lost += 1;\n    // self.kept += 1;\n    self.twice += 1;\n    self.twice += 1;\n}\n#[cfg(test)]\nmod tests {\n    fn t() {\n        self.lost += 1;\n    }\n}\n",
        )]);
        let said = |by| unheld(&once, &at("wz-capture/c.rs", by));
        assert_eq!(said("self.lost += 1"), None);
        assert_eq!(
            said("self.kept += 1").as_deref(),
            Some("wz-capture/c.rs does not hold `self.kept += 1`")
        );
        assert_eq!(
            said("self.twice += 1").as_deref(),
            Some("wz-capture/c.rs holds `self.twice += 1` in 2 places; name the function")
        );
        let refused = [
            (
                within("wz-capture/d.rs", "one", "x"),
                "wz-capture/d.rs is not in the tree",
            ),
            (
                within("wz-capture/c.rs", "two", "x"),
                "wz-capture/c.rs defines no two",
            ),
            (
                within("wz-capture/c.rs", "C::go", "x"),
                "wz-capture/c.rs defines no C::go",
            ),
            (
                within("wz-capture/c.rs", "B::go", "self.lost += 1"),
                "wz-capture/c.rs B::go does not hold `self.lost += 1`",
            ),
            (
                within("wz-capture/c.rs", "go", "self.lost += 1"),
                "wz-capture/c.rs defines 2 go functions; name it by its type",
            ),
        ];
        for (counted, why) in refused {
            assert_eq!(
                unheld(&corpus, &counted).as_deref(),
                Some(why),
                "{counted:?}"
            );
        }
    }

    #[test]
    fn discard_site_lint_reports_an_unaccounted_site_a_stale_entry_and_an_unheld_count() {
        let corpus = Corpus::in_memory([
            (
                "crates/wz-capture/src/a/b.rs",
                "fn f() {\n    v.pop();\n    w.remove(0);\n    let x = u.pop();\n    keep(x);\n    t.remove(1);\n}\n#[cfg(test)]\nmod tests {\n    fn g() {\n        s.pop();\n    }\n}\n",
            ),
            ("crates/wz-capture/src/a/b_tests.rs", "fn h() {\n    r.pop();\n}\n"),
            ("crates/wz-capture/src/a/c.rs", "fn counts() {\n    self.lost += 1;\n}\n"),
        ]);
        let counted = within("wz-capture/a/c.rs", "counts", "self.lost += 1");
        let allowed: [Allowed; 4] = [
            ("wz-capture/a/b.rs", "w.remove(0);", counted, "fine"),
            (
                "wz-capture/a/b.rs",
                "let x = u.pop();",
                counted,
                "used, so stale",
            ),
            ("wz-capture/a/b.rs", "gone();", counted, "left"),
            (
                "wz-capture/a/b.rs",
                "t.remove(1);",
                within("wz-capture/a/c.rs", "counts", "self.kept += 1"),
                "counted nowhere",
            ),
        ];
        let judged = judge(&corpus, &population(&corpus), &allowed, &|_| true);
        assert_eq!(judged.findings, ["wz-capture/a/b.rs:2: v.pop();"]);
        assert_eq!(
            judged.stale,
            [
                "wz-capture/a/b.rs: let x = u.pop();",
                "wz-capture/a/b.rs: gone();"
            ]
        );
        assert_eq!(
            judged.unheld,
            ["wz-capture/a/b.rs: t.remove(1);: wz-capture/a/c.rs counts does not hold `self.kept += 1`"]
        );
        assert_eq!(judged.total, 4);
    }

    #[test]
    fn discard_site_lint_allowed_list_is_well_formed() {
        assert_eq!(ALLOWED.len(), 55);
        assert!(ALLOWED.iter().all(|(f, l, c, r)| {
            !f.is_empty()
                && !l.is_empty()
                && !r.is_empty()
                && !c.file.is_empty()
                && !c.by.is_empty()
                && c.item != Some("")
        }));
        let mut sites: Vec<(&str, &str)> = ALLOWED.iter().map(|(f, l, _, _)| (*f, *l)).collect();
        sites.sort_unstable();
        sites.dedup();
        assert_eq!(sites.len(), ALLOWED.len(), "a site is registered once");
    }

    #[test]
    fn discard_site_lint_answers_a_change_for_its_files_and_the_rows_that_name_them() {
        let drops = "fn f() {\n    v.pop();\n}\n";
        let tree = Corpus::in_memory([
            ("crates/wz-capture/src/a.rs", drops),
            ("crates/wz-capture/src/b.rs", drops),
            ("crates/wz-capture/src/c.rs", "fn counts() {}\n"),
        ]);
        let counted = within("wz-capture/c.rs", "counts", "self.lost += 1");
        let allowed: [Allowed; 2] = [
            ("wz-capture/b.rs", "v.pop();", counted, "counted"),
            (
                "wz-capture/gone.rs",
                "w.pop();",
                within("wz-capture/a.rs", "f", "v.pop"),
                "left",
            ),
        ];
        let said = |paths: &[&str]| -> Vec<String> {
            changed(&tree, &Moved::of(paths), &allowed)
                .into_iter()
                .map(|found| found.key)
                .collect()
        };
        // Red if a file that did not move is answered for, or a line is part of the key.
        assert_eq!(
            said(&["crates/wz-capture/src/a.rs"]),
            ["wz-capture/a.rs: v.pop();: removed with nothing accounting for it"]
        );
        // Red if a row outlives the file it names, or its count the function that made it.
        assert_eq!(
            said(&["crates/wz-capture/src/gone.rs"]),
            ["wz-capture/gone.rs: w.pop();: registered, and drops nothing"]
        );
        assert_eq!(said(&["crates/wz-capture/src/c.rs"]).len(), 1);
        assert_eq!(said(&["crates/wz-capture/src/b.rs"]), [""; 0]);
        // The rows themselves moved: every file is asked, the named ones the fixture lacks too.
        assert_eq!(said(&[OWN]).len(), 3 + SRC_FILES.len());
        assert_eq!(said(&[SRC_FILES[0]]).len(), 1);
        assert!(GATE.change(&tree, &Moved::of(&["docs/a.md"])).is_none());
    }
}
