// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `json-integer-cell`: every JSON cell that takes the integer door is named where a consumer
//! reads about it -- the integer paragraph of the dissect header and its document's revision row.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! json_integer_cell_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every JSON cell that takes the integer door (`u64_into` and its allocating form) is named where
//! a consumer reads about it. The sites are derived: every call of a door in the non-test code of a
//! crate under `crates/`, by its enclosing function, with comments, strings and test modules masked
//! out. `CELLS` must declare exactly as many cells for each function as it has calls, and each
//! declared cell must be named in the revision row of its document and in the integer paragraph of
//! the public header.
//!
//! # Differences from the script
//!
//! 1. The writers read are the corpus's files matching `crates/*/src/**/*.rs`; Python globs the
//!    working tree, untracked files included (README, case 12).
//! 2. A writer that is not UTF-8, or a missing header or revision file: Python dies with a
//!    traceback (exit 1); the port reports the file on stderr, exit 1.
//! 3. The masking, the fn spans and the call sites are measured in bytes where Python measures
//!    characters; every comparison is between offsets of one text, and the look-back before a
//!    call is sixteen characters in both, so the sites found are the same.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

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

/// The integer door, its allocating form, and its form on a structured writer.
const DOORS: [&str; 3] = ["u64_into", "u64_json", "uint_exact"];
/// Where each door is DEFINED: a call inside these bodies is the door, not a cell.
const DOOR_DEFINITIONS: [(&str, &str); 2] = [
    ("crates/wz-session-core/src/json.rs", "u64_into"),
    ("crates/wz-capture/src/report.rs", "u64_json"),
];
const HEADER: &str = "crates/wz-capi-dissect/include/wz_dissect.h";
const HEADER_START: &str = "AN INTEGER A JSON NUMBER WOULD MISREAD IS A STRING";
const HEADER_END: &str = "@values";
const DOC_REVISION: &str = "crates/wz-capture/src/doc_revision.rs";

/// The revision at which each document took the rule, in the order the header's `Revisions:`
/// sentence names them.
const RULE_REVISION: &[(&str, u32)] = &[
    ("fields", 23),
    ("census", 16),
    ("summary", 5),
    ("retention", 2),
    ("e2e_wrap", 1),
    ("e2e_open", 1),
    ("transport_build", 1),
    ("transport_layout", 1),
    ("session_table", 1),
    ("field_values", 2),
    ("transfers", 1),
];

/// One cell a writer sends through the door, and the phrases that must name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    document: &'static str,
    name: &'static str,
    header: &'static str,
    row: &'static str,
    /// The revision at which this cell first existed under the rule, when later than its
    /// document's rule revision.
    born: Option<u32>,
}

impl Cell {
    const fn new(
        document: &'static str,
        name: &'static str,
        header: &'static str,
        row: &'static str,
    ) -> Cell {
        Cell {
            document,
            name,
            header,
            row,
            born: None,
        }
    }

    const fn born(mut self, revision: u32) -> Cell {
        self.born = Some(revision);
        self
    }
}

const ID_HEADER: &str = "the `id` and `solicited_by` values the census and the summary write";
const HALVES_HEADER: &str = "the `lease_ms` and `last_seen_ts_ns` of a flow's `halves`";
const PARAMETERS_HEADER: &str = "the integer `value` of each entry of a flow's `context.parameters` and of its halves' `parameters`";
const PARAMETERS_ROW: &str = "integer `value` of a `parameters` entry";
const FLOORED_HEADER: &str = "the `at_least` and `stated` of an `sn_mask` or `batch_size` entry of a flow's `context.parameters`";
const LATENCY_HEADER: &str =
    "the `min_ns`, `max_ns`, `mean_ns` and `total_ns` of a census latency object";
const OBSERVED_HEADER: &str =
    "the `messages`, `trimmed` and `unobserved` of a census's `observed` object";
const OBSERVED_ROW: &str = "`messages`, `trimmed` and `unobserved` take the integer rule";
const E2E_FIELD_HEADER: &str = "the `raw` and `value` of an `e2e_wrap` or `e2e_open` field and the `value` of each of its `parts`";
const E2E_DOCUMENT_HEADER: &str =
    "the `crc_computed` and `length_field` of an `e2e_wrap` or `e2e_open` document";
const E2E_BLOCK_HEADER: &str = "the `crc_computed`, `length_field`, `length_expected`, `counter` and `silence_ms` of an `e2e` block and the `value` of each entry of its `slot.identity`";
const E2E_BLOCK_FACTS_HEADER: &str =
    "the `previous_counter`, `counter_step`, `max_gap` and `timeout_ms` of an `e2e` block";
const SEQUENCE_PARTS_HEADER: &str =
    "the `unfilled`, `pending` and `untracked` of the summary's `sequence` group";
const SEQUENCE_PARTS_ROW: &str = "`unfilled`, `pending` and `untracked` take the integer rule";

const TRANSFERS_HEADER: &str = "the `id`, `receiver`, `target` and `longest_silence_ns` of a `transfers` row, the `time_ns` of its places and the `value` of its `roles`";

/// (file, enclosing fn) -> the cells that function writes through a door, one per call.
const CELLS: &[(&str, &str, &[Cell])] = &[
    (
        "crates/wz-session-core/src/dissect.rs",
        "push_tree",
        &[
            Cell::new("fields", "a `bits` field's value", "a `uint` (and a `bits`) field's `value`", "`bits`"),
            Cell::new("fields", "a `uint` field's value", "a `uint` (and a `bits`) field's `value`", "`uint`"),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_session_row",
        &[
            Cell::new("fields", "a row's sn.missing", "the `missing` of a row's `sn`", "`sn.missing`"),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_keyexpr_miss",
        &[
            Cell::new("fields", "a carried entry's keyexpr_id", "the `keyexpr_id` of a `carried` entry", "`keyexpr_id` is a protocol field's value").born(24),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_halves",
        &[
            Cell::new("fields", "a half's lease_ms", HALVES_HEADER, "`lease_ms` is a wire field's value").born(25),
            Cell::new("fields", "a half's last_seen_ts_ns", HALVES_HEADER, "`last_seen_ts_ns` a nanosecond instant").born(25),
            Cell::new("fields", "a half's parameters.lease_ms value", PARAMETERS_HEADER, PARAMETERS_ROW).born(45),
            Cell::new("fields", "a half's initial_sn", "the `initial_sn` of a flow's `halves`", "`initial_sn` is the ring origin the direction's own `Open` announced").born(70),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "write_tcp",
        &[
            Cell::new("fields", "a tcp instant", "the instants of a flow's `tcp`", "the `tcp` instants are nanoseconds since 1970").born(78),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "write_handshake",
        &[
            Cell::new("fields", "a handshake instant", "the instants of a flow's `handshake`", "the `handshake` instants are nanoseconds since 1970").born(79),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "write_dns",
        &[
            Cell::new("fields", "a dns instant", "the instants of the document's `dns`", "the `dns` instants are nanoseconds since 1970").born(80),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_parameters",
        &[
            Cell::new("fields", "a context parameters entry's integer value", PARAMETERS_HEADER, PARAMETERS_ROW).born(45),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "floored",
        &[
            Cell::new("fields", "a floored parameters entry's value, at_least and stated", FLOORED_HEADER, "`at_least` takes the integer rule").born(47),
        ],
    ),
    (
        "crates/wz-capture/src/census_json.rs",
        "interests_json",
        &[
            Cell::new("census", "declarations[].id", ID_HEADER, "`declarations[].id`"),
            Cell::new("census", "a declaration's unresolved.id", ID_HEADER, "`unresolved.id`"),
            Cell::new("census", "declarations[].solicited_by", ID_HEADER, "`declarations[].solicited_by`"),
            Cell::new("census", "requests[].id", ID_HEADER, "`requests[].id`"),
        ],
    ),
    (
        "crates/wz-capture/src/census_json.rs",
        "keyexprs_json",
        &[
            Cell::new("census", "an unresolved alias's id", ID_HEADER, "an unresolved alias's `id`"),
        ],
    ),
    (
        "crates/wz-capture/src/census_json.rs",
        "push_latency",
        &[
            Cell::new("census", "a latency's min_ns, max_ns and mean_ns", LATENCY_HEADER, "`min_ns`, `max_ns`, `mean_ns` and `total_ns`").born(17),
            Cell::new("census", "a latency's total_ns", LATENCY_HEADER, "`total_ns` is a SUM").born(17),
        ],
    ),
    (
        "crates/wz-capture/src/census_json.rs",
        "observed_into",
        &[
            Cell::new("census", "the observed object's messages", OBSERVED_HEADER, OBSERVED_ROW).born(25),
            Cell::new("census", "the observed object's trimmed", OBSERVED_HEADER, OBSERVED_ROW).born(25),
            Cell::new("census", "the observed object's unobserved", OBSERVED_HEADER, OBSERVED_ROW).born(25),
        ],
    ),
    (
        "crates/wz-capture/src/report.rs",
        "capture_json",
        &[
            Cell::new("summary", "an interest's id", ID_HEADER, "the `id` and `solicited_by` of an interest"),
            Cell::new("summary", "an interest's solicited_by", ID_HEADER, "`solicited_by` of an interest"),
            Cell::new("summary", "a request's id", ID_HEADER, "the `id` of a request"),
        ],
    ),
    (
        "crates/wz-capture/src/report.rs",
        "throughput_json",
        &[
            Cell::new("summary", "an unresolved alias's id", ID_HEADER, "of an unresolved alias"),
        ],
    ),
    (
        "crates/wz-capture/src/report.rs",
        "sequence_json",
        &[
            Cell::new("summary", "the sequence group's missing", "of the summary's `sequence` group", "the sequence group's `missing`"),
            Cell::new("summary", "the sequence group's unfilled", SEQUENCE_PARTS_HEADER, SEQUENCE_PARTS_ROW).born(12),
            Cell::new("summary", "the sequence group's pending", SEQUENCE_PARTS_HEADER, SEQUENCE_PARTS_ROW).born(12),
            Cell::new("summary", "the sequence group's untracked", SEQUENCE_PARTS_HEADER, SEQUENCE_PARTS_ROW).born(12),
        ],
    ),
    (
        "crates/wz-capture/src/retention_json.rs",
        "retention_json",
        &[
            Cell::new("retention", "oldest_ts_ns", "`oldest_ts_ns` in the retention document", "`oldest_ts_ns`"),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_row.rs",
        "write_opened",
        &[
            Cell::new("fields", "an e2e block's crc_computed", E2E_BLOCK_HEADER, "`crc_computed`").born(34),
            Cell::new("fields", "an e2e block's length_field", E2E_BLOCK_HEADER, "`length_field`").born(34),
            Cell::new("fields", "an e2e block's length_expected", E2E_BLOCK_HEADER, "`length_expected`").born(34),
            Cell::new("fields", "an e2e block's counter", E2E_BLOCK_HEADER, "a frame's `counter`").born(34),
            Cell::new("fields", "an identity entry's value", E2E_BLOCK_HEADER, "the `value` of each `identity` entry").born(34),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_segment_integer",
        &[
            Cell::new("fields", "a segment block's integers", "every integer of a `segment` block", "every integer of a `segment` block").born(59),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_hole_integer",
        &[
            Cell::new("fields", "a row's sn.filled_sn and sn.hole_remaining", "the `filled_sn` and `hole_remaining` of a row's `sn`", "`filled_sn` and `hole_remaining` take the integer rule").born(90),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_chain_sn",
        &[
            Cell::new("fields", "a chain's expected_sn and received_sn", "the `expected_sn` and `received_sn` of a row's `chain`", "The SNs take the integer rule").born(62),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_ended_integer",
        &[
            Cell::new("fields", "an ended chain's first_sn, last_sn and keyexpr_id", "the `first_sn`, `last_sn` and `keyexpr_id` of a flow's `ended_chains` entry", "The integer rule applies to an entry's `first_sn`, `last_sn` and `keyexpr_id`").born(63),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_message_facts",
        &[
            Cell::new("fields", "a carried entry's declared_id and timestamp_ntp64", "the `declared_id` and `timestamp_ntp64` of a `carried` entry", "The integer rule applies to an entry's `declared_id` and `timestamp_ntp64`").born(64),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_row_header_facts",
        &[
            Cell::new("fields", "a row's transport_header.sn", "the `sn` of a row's `transport_header`", "and to the `sn` of a row's `transport_header`").born(64),
        ],
    ),
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_keyexpr_wire",
        &[
            Cell::new("fields", "a carried entry's keyexpr_wire_id", "the `keyexpr_wire_id` of a `carried` entry", "`keyexpr_wire_id` takes the integer rule").born(89),
        ],
    ),
    (
        "crates/wz-capture/src/field_values.rs",
        "push_piece_integer",
        &[
            Cell::new("field_values", "a record segment's integers", "every integer of a record's `segment` in the values document", "every integer of a record's `segment`"),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_row.rs",
        "write_optional",
        &[
            Cell::new("fields", "an e2e block's silence_ms", E2E_BLOCK_HEADER, "`silence_ms`").born(34),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_row.rs",
        "write_counter_fact",
        &[
            Cell::new("fields", "an e2e block's previous_counter, counter_step, max_gap and timeout_ms", E2E_BLOCK_FACTS_HEADER, "`previous_counter`, `counter_step`, `max_gap` and `timeout_ms`").born(35),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_json.rs",
        "write_fields",
        &[
            Cell::new("e2e_wrap", "a field's raw", E2E_FIELD_HEADER, "a field's `raw`"),
            Cell::new("e2e_wrap", "a field's value", E2E_FIELD_HEADER, "a field's `value`"),
            Cell::new("e2e_wrap", "a part's value", E2E_FIELD_HEADER, "a part's `value`"),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_json.rs",
        "wrap_frame",
        &[
            Cell::new("e2e_wrap", "crc_computed", E2E_DOCUMENT_HEADER, "`crc_computed`"),
            Cell::new("e2e_wrap", "length_field", E2E_DOCUMENT_HEADER, "`length_field`"),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_json.rs",
        "opened_head",
        &[
            Cell::new("e2e_open", "crc_computed", E2E_DOCUMENT_HEADER, "`crc_computed`"),
            Cell::new("e2e_open", "length_field", E2E_DOCUMENT_HEADER, "`length_field`"),
            Cell::new("e2e_open", "length_expected", "the `length_expected` of an `e2e_open` document", "`length_expected`"),
        ],
    ),
    (
        "crates/wz-capture/src/e2e_json.rs",
        "open_expecting_document",
        &[
            Cell::new("e2e_open", "a difference's expected", "the `expected` and `found` of a difference in the `expectation` of an `e2e_open` document", "the `expected` and the `found` value of a difference").born(3),
            Cell::new("e2e_open", "a difference's found", "the `expected` and `found` of a difference in the `expectation` of an `e2e_open` document", "the `expected` and the `found` value of a difference").born(3),
        ],
    ),
    (
        "crates/wz-capture/src/proto_decode_json.rs",
        "write_integer",
        &[
            Cell::new("e2e_open", "a body field's integer value", "the integer `value` of a field in the `body` listing of an `e2e_open` document", "the integer `value` of a field of the body").born(2),
        ],
    ),
    (
        "crates/wz-capture/src/session_table_json.rs",
        "push_instant",
        &[
            Cell::new("session_table", "a row's first_seen_ts_ns and last_seen_ts_ns", "the `first_seen_ts_ns` and `last_seen_ts_ns` of a `session_table` row", "`first_seen_ts_ns` and `last_seen_ts_ns` are nanoseconds since 1970"),
        ],
    ),
    // One writer of a place, which the fields document's `begun` takes too (fields 103 states its
    // `time_ns` under the rule): one call, so one cell, named by the document it came from.
    (
        "crates/wz-capture/src/fields_json.rs",
        "push_at",
        &[
            Cell::new("transfers", "a place's time_ns", TRANSFERS_HEADER, "`time_ns`"),
        ],
    ),
    (
        "crates/wz-capture/src/transfers_json.rs",
        "made",
        &[
            Cell::new("transfers", "a joined message's target", TRANSFERS_HEADER, "`target`"),
        ],
    ),
    (
        "crates/wz-capture/src/transfers_json.rs",
        "push_row",
        &[
            Cell::new("transfers", "a row's id", TRANSFERS_HEADER, "`id`"),
            Cell::new("transfers", "a receiver's number", TRANSFERS_HEADER, "`receiver`"),
            Cell::new("transfers", "a row's longest_silence_ns", TRANSFERS_HEADER, "`longest_silence_ns`"),
        ],
    ),
    (
        "crates/wz-capture/src/transport_layout_json.rs",
        "push_cell",
        &[
            Cell::new("transport_build", "a layout row's value, min, max, stored and ring_max", "the `value`, `min`, `max`, `stored` and `ring_max` of a `transport_build` or `transport_layout` layout row", "a layout row's `value`, `min`, `max`, `stored` and `ring_max`"),
        ],
    ),
];

// ---------------------------------------------------------------------------------------------
// Masking: comments and literals blanked, offsets kept.

/// `text` with comments and string/char literal contents replaced by spaces; newlines survive.
fn mask(text: &str) -> String {
    let src: Vec<char> = text.chars().collect();
    let n = src.len();
    let mut out = src.clone();
    let blank = |out: &mut Vec<char>, a: usize, b: usize| {
        for c in out.iter_mut().take(b.min(n)).skip(a) {
            if *c != '\n' {
                *c = ' ';
            }
        }
    };
    let starts = |i: usize, pat: &str| -> bool {
        let pat: Vec<char> = pat.chars().collect();
        i + pat.len() <= n && src[i..i + pat.len()] == pat[..]
    };
    let find = |from: usize, pat: &[char]| -> Option<usize> {
        (from..=n.saturating_sub(pat.len()))
            .find(|&k| k + pat.len() <= n && src[k..k + pat.len()] == *pat)
    };
    let mut i = 0;
    while i < n {
        let c = src[i];
        if starts(i, "//") {
            let j = find(i, &['\n']).unwrap_or(n);
            blank(&mut out, i, j);
            i = j;
        } else if starts(i, "/*") {
            let (mut depth, mut j) = (1, i + 2);
            while j < n && depth > 0 {
                if starts(j, "/*") {
                    depth += 1;
                    j += 2;
                } else if starts(j, "*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == 'r'
            && raw_hashes(&src[i..]).is_some()
            && (i == 0 || !(src[i - 1].is_alphanumeric() || src[i - 1] == '_'))
        {
            let hashes = raw_hashes(&src[i..]).unwrap_or(0);
            let mut close = vec!['"'];
            close.extend(std::iter::repeat_n('#', hashes));
            let end = match find(i + 2 + hashes, &close) {
                Some(at) => at + 1 + hashes,
                None => n,
            };
            blank(&mut out, i + 1, end);
            i = end;
        } else if c == '"' {
            let mut j = i + 1;
            while j < n && src[j] != '"' {
                j += if src[j] == '\\' { 2 } else { 1 };
            }
            blank(&mut out, i + 1, j);
            i = j + 1;
        } else if c == '\'' {
            match char_literal(&src[i..]) {
                Some(len) => {
                    blank(&mut out, i + 1, i + len - 1);
                    i += len;
                }
                None => i += 1,
            }
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

/// `re.match(r'r(#*)"', s)`: the count of hashes of a raw string's opening.
fn raw_hashes(s: &[char]) -> Option<usize> {
    let hashes = s.iter().skip(1).take_while(|&&c| c == '#').count();
    (s.first() == Some(&'r') && s.get(1 + hashes) == Some(&'"')).then_some(hashes)
}

/// `re.match(r"'(\\.[^']*|[^\\'\n])'", s)`: the length of the char literal opening `s`.
fn char_literal(s: &[char]) -> Option<usize> {
    match s.get(1)? {
        '\\' => {
            if *s.get(2)? == '\n' {
                return None;
            }
            let close = s.iter().skip(3).position(|&c| c == '\'')?;
            Some(3 + close + 1)
        }
        '\'' | '\n' => None,
        _ => (s.get(2) == Some(&'\'')).then_some(3),
    }
}

/// The offset of the brace that closes the one at `open_at`, or the text's end.
fn matching_brace(masked: &str, open_at: usize) -> usize {
    let mut depth = 0i64;
    for (k, b) in masked.bytes().enumerate().skip(open_at) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    masked.len()
}

static TEST_MOD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{",
        pyre::NONE,
    )
});
static FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z_]\w*)", pyre::NONE));
static CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"\b({})\s*\(", DOORS.join("|")), pyre::NONE));
static FN_BEFORE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+$", pyre::NONE));

/// (enclosing fn, line) of every door call in the non-test code of one file.
fn door_sites(text: &str) -> Vec<(String, usize)> {
    let first = mask(text);
    let blanked: Vec<(usize, usize)> = TEST_MOD
        .finditer(&first)
        .iter()
        .map(|m| (m.start(), matching_brace(&first, m.end() - 1)))
        .collect();
    let masked: String = first
        .char_indices()
        .map(|(at, c)| {
            if c != '\n' && blanked.iter().any(|&(a, b)| a <= at && at <= b) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    for m in FN.finditer(&masked) {
        let brace = masked[m.end()..].find('{').map(|k| k + m.end());
        let semi = masked[m.end()..].find(';').map(|k| k + m.end());
        let Some(brace) = brace else {
            continue;
        };
        if semi.is_some_and(|semi| semi < brace) {
            continue;
        }
        spans.push((
            m.start(),
            matching_brace(&masked, brace),
            m.g(1).to_string(),
        ));
    }
    let mut sites = Vec::new();
    for c in CALL.finditer(&masked) {
        let before = &masked[..c.start()];
        let back = before.char_indices().rev().nth(15).map_or(0, |(at, _)| at);
        if FN_BEFORE.search(&before[back..]).is_some() {
            continue;
        }
        let name = spans
            .iter()
            .filter(|s| s.0 < c.start() && c.start() <= s.1)
            .min_by_key(|s| s.1 - s.0)
            .map_or("?".to_string(), |s| s.2.clone());
        sites.push((name, before.matches('\n').count() + 1));
    }
    sites
}

type Found = BTreeMap<(String, String), Vec<usize>>;

fn derive_sites<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Found {
    let mut sorted: Vec<(&str, &str)> = files.into_iter().collect();
    sorted.sort();
    let mut found = Found::new();
    for (rel, text) in sorted {
        if rel.rsplit('/').next() == Some("tests.rs") {
            continue;
        }
        for (name, line) in door_sites(text) {
            if DOOR_DEFINITIONS.contains(&(rel, name.as_str())) {
                continue;
            }
            found.entry((rel.to_string(), name)).or_default().push(line);
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------
// The three checks.

static FLAT_MARK: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(?:///|//!|//|\*)\s?", pyre::M));
static WS: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s+", pyre::NONE));

fn flat(s: &str) -> String {
    let s = FLAT_MARK.sub_str(s, "");
    py::strip(&WS.sub_str(&s, " ")).to_string()
}

fn lines_of(lines: &[usize]) -> String {
    lines
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

type Cells = BTreeMap<(String, String), Vec<Cell>>;

fn table() -> Cells {
    CELLS
        .iter()
        .map(|(file, name, cells)| ((file.to_string(), name.to_string()), cells.to_vec()))
        .collect()
}

fn site_findings(found: &Found, cells: &Cells) -> Vec<String> {
    let keys: BTreeSet<&(String, String)> = found.keys().chain(cells.keys()).collect();
    let mut out = Vec::new();
    for key in keys {
        let (rel, name) = key;
        let have = found.get(key).map_or(&[][..], Vec::as_slice);
        let want = cells.get(key).map_or(&[][..], Vec::as_slice);
        if want.is_empty() {
            out.push(format!(
                "{rel}: `{name}` writes {} cell(s) through the integer door (line(s) {}) that \
                 CELLS does not declare. Name each cell, and say it in the header's integer \
                 paragraph and in its document's row.",
                have.len(),
                lines_of(have)
            ));
        } else if have.is_empty() {
            out.push(format!(
                "{rel}: CELLS declares `{name}`, which calls no integer door any more"
            ));
        } else if have.len() != want.len() {
            out.push(format!(
                "{rel}: `{name}` calls the integer door {} time(s) (line(s) {}) and CELLS \
                 declares {} cell(s) for it",
                have.len(),
                lines_of(have),
                want.len()
            ));
        }
    }
    out
}

fn header_paragraph(header: &str) -> Option<String> {
    let start = header.find(HEADER_START)?;
    let end = header[start..]
        .find(HEADER_END)
        .map_or(header.len(), |k| k + start);
    Some(flat(&header[start..end]))
}

fn revisions(rule: &[(&str, u32)]) -> String {
    rule.iter()
        .map(|(d, r)| format!("{d} {r}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn header_findings(header: &str, cells: &[Cell], rule: &[(&str, u32)]) -> Vec<String> {
    let Some(para) = header_paragraph(header) else {
        return vec![format!(
            "{HEADER}: the integer paragraph (`{HEADER_START}`) is not there"
        )];
    };
    let mut out: Vec<String> = cells
        .iter()
        .filter(|c| !para.contains(&flat(c.header)))
        .map(|c| {
            format!(
                "{HEADER}: the integer paragraph does not name {}'s {} (it should say: {})",
                c.document,
                c.name,
                flat(c.header)
            )
        })
        .collect();
    let want = format!("Revisions: {}.", revisions(rule));
    if !para.contains(&want) {
        out.push(format!(
            "{HEADER}: the integer paragraph's revision sentence is not `{want}`"
        ));
    }
    out
}

static CONST_FOR: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"pub const ([A-Z0-9_]+): &str = "([a-z0-9_]+)";"#,
        pyre::NONE,
    )
});

fn row_comment(doc_revision: &str, document: &str, revision: u32) -> Option<String> {
    let consts: BTreeMap<&str, &str> = CONST_FOR
        .finditer(doc_revision)
        .iter()
        .map(|m| (m.g(2), m.g(1)))
        .collect();
    let name = consts.get(document)?;
    let row = Re::new(
        &format!(
            r"((?:^[ \t]*//[^\n]*\n)+)[ \t]*DocumentShape \{{\s*document: {name},\s*revision: {revision},"
        ),
        pyre::M,
    );
    row.search(doc_revision).map(|m| flat(m.g(1)))
}

/// Each cell is looked for in the row of the revision it was born under.
fn row_findings(doc_revision: &str, cells: &[Cell], rule: &[(&str, u32)]) -> Vec<String> {
    let mut out = Vec::new();
    for &(doc, rule_rev) in rule {
        let mine: Vec<&Cell> = cells.iter().filter(|c| c.document == doc).collect();
        let mut revs: BTreeSet<u32> = mine.iter().filter_map(|c| c.born).collect();
        revs.insert(rule_rev);
        for rev in revs {
            let here: Vec<&&Cell> = mine
                .iter()
                .filter(|c| c.born.unwrap_or(rule_rev) == rev)
                .collect();
            let Some(text) = row_comment(doc_revision, doc, rev) else {
                out.push(format!(
                    "{DOC_REVISION}: no commented `DocumentShape` row for {doc} revision {rev}"
                ));
                continue;
            };
            for c in here {
                if !text.contains(&flat(c.row)) {
                    out.push(format!(
                        "{DOC_REVISION}: the {doc} revision {rev} row does not name {} (it should \
                         say: {})",
                        c.name,
                        flat(c.row)
                    ));
                }
            }
        }
    }
    out
}

/// Whether `rel` matches `crates/*/src/**/*.rs`.
fn is_writer(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() >= 4 && parts[0] == "crates" && parts[2] == "src" && rel.ends_with(".rs")
}

/// A file's text as `read_text(encoding="utf-8")` gives it, or the line saying why not.
fn read(corpus: &Corpus, rel: &str) -> Result<String, String> {
    let file = corpus.file(rel).ok_or_else(|| {
        format!(
            "FileNotFoundError: [Errno 2] No such file or directory: {}",
            py_str(rel)
        )
    })?;
    let bytes = file.bytes().map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(bytes).map_err(|e| format!("UnicodeDecodeError: {rel}: {e}"))?;
    Ok(py::universal_newlines(text))
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let mut files: Vec<(String, String)> = Vec::new();
    for (rel, entry) in corpus.entries_in(&["crates/*/src/**/*.rs"]) {
        if !entry.is_blob() || !is_writer(rel) {
            continue;
        }
        match read(corpus, rel) {
            Ok(text) => files.push((rel.clone(), text)),
            Err(e) => return Report::refused(e),
        }
    }
    let found = derive_sites(files.iter().map(|(r, t)| (r.as_str(), t.as_str())));
    let mut report = Report::default();
    if found.is_empty() {
        report.out(
            "json-integer-cell: FAIL -- no integer-door call found anywhere; the reader stopped \
             reading",
        );
        report.code = 1;
        return report;
    }
    let cells: Vec<Cell> = CELLS
        .iter()
        .flat_map(|(_, _, c)| c.iter().copied())
        .collect();
    let (header, doc_revision) = match (read(corpus, HEADER), read(corpus, DOC_REVISION)) {
        (Ok(h), Ok(d)) => (h, d),
        (Err(e), _) | (_, Err(e)) => return Report::refused(e),
    };
    let mut findings = site_findings(&found, &table());
    findings.extend(header_findings(&header, &cells, RULE_REVISION));
    findings.extend(row_findings(&doc_revision, &cells, RULE_REVISION));
    if !findings.is_empty() {
        report.out(format!(
            "json-integer-cell: FAIL -- {} finding(s)",
            findings.len()
        ));
        for f in findings {
            report.out(format!("  {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  json-integer-cell: {} door call(s) in {} writer function(s) over {} file(s), each \
         named in the header and in its document's row ({})",
        found.values().map(Vec::len).sum::<usize>(),
        found.len(),
        files.len(),
        revisions(RULE_REVISION)
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const SELFTEST_SRC: &str = concat!(
    "fn a(out: &mut String) {\n",
    "    // u64_into(1, out) in a comment is not a call\n",
    "    let s = \"u64_into(2, out)\";\n",
    "    let _l: &'static str = s;\n",
    "    u64_into(3, out);\n",
    "    let c = |x| { json::u64_into(x, out) };\n",
    "}\n",
    "fn encode(v: u64) { encode_vle_u64_into(v); }\n",
    "fn u64_json(v: u64) -> String { let mut s = String::new(); u64_into(v, &mut s); s }\n",
    "#[cfg(test)]\nmod tests {\n    fn t() { u64_into(9, &mut String::new()); }\n}\n",
    "fn b() { let _ = r#\"u64_json(1)\"#; u64_json(4); }\n",
);

const SELFTEST_HEADER: &str = concat!(
    " * \u{26a0} AN INTEGER A JSON NUMBER WOULD MISREAD IS A STRING (fields 2).\n",
    " * It applies to the `x` cell and to the\n * `y` cell. Revisions: fields 2.\n *\n * @values x\n",
);

const SELFTEST_ROWS: &str = concat!(
    "pub const FIELDS: &str = \"fields\";\n",
    "    // the row names `x` and\n    // `y` too.\n",
    "    DocumentShape {\n        document: FIELDS,\n        revision: 2,\n",
);

const C1: Cell = Cell::new("fields", "x", "the `x` cell", "`x`");
const C2: Cell = Cell::new("fields", "y", "the `y` cell", "`y`");
const CZ: Cell = Cell::new("fields", "z", "the `z` cell", "`z`").born(4);
const RULE: &[(&str, u32)] = &[("fields", 2)];

fn later_rows() -> String {
    format!(
        "{SELFTEST_ROWS}        keys: K,\n        retiring: &[],\n    }},\n    // a later revision \
         names `z` as well.\n    DocumentShape {{\n        document: FIELDS,\n        revision: 4,\n"
    )
}

fn sites_repr(sites: &[(String, usize)]) -> String {
    let items: Vec<String> = sites
        .iter()
        .map(|(f, l)| format!("({}, {l})", py_str(f)))
        .collect();
    format!("[{}]", items.join(", "))
}

fn keys_repr(found: &Found) -> String {
    let items: Vec<String> = found
        .keys()
        .map(|(r, f)| format!("({}, {})", py_str(r), py_str(f)))
        .collect();
    format!("[{}]", items.join(", "))
}

fn found_repr(found: &Found) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|((r, f), lines)| {
            let lines: Vec<String> = lines.iter().map(usize::to_string).collect();
            format!("({}, {}): [{}]", py_str(r), py_str(f), lines.join(", "))
        })
        .collect();
    format!("{{{}}}", items.join(", "))
}

fn selftest_failures() -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    let mut expect = |label: &str, got: String, want: &str| {
        if got != want {
            failures.push(format!("{label}: got {got}, want {want}"));
        }
    };

    let mut sites = door_sites(SELFTEST_SRC);
    sites.sort();
    expect(
        "calls by fn, comments/strings/tests masked",
        sites_repr(&sites),
        "[('a', 5), ('a', 6), ('b', 14), ('u64_json', 9)]",
    );
    let found = derive_sites([("crates/wz-capture/src/report.rs", SELFTEST_SRC)]);
    expect(
        "the door definition is not a cell",
        keys_repr(&found),
        "[('crates/wz-capture/src/report.rs', 'a'), ('crates/wz-capture/src/report.rs', 'b')]",
    );
    expect(
        "a separate tests.rs is test code",
        found_repr(&derive_sites([(
            "crates/wz-capture/src/x/tests.rs",
            "fn t() { u64_json(1); }\n",
        )])),
        "{}",
    );

    let key = ("f.rs".to_string(), "a".to_string());
    let one = |lines: &[usize]| Found::from([(key.clone(), lines.to_vec())]);
    let declared = |cells: &[Cell]| Cells::from([(key.clone(), cells.to_vec())]);
    expect(
        "a matching table is clean",
        py_str_list(&site_findings(&one(&[5, 6]), &declared(&[C1, C2]))),
        "[]",
    );
    let header_y = SELFTEST_HEADER.replace("`y`", "`q`");
    let rows_y = SELFTEST_ROWS.replace("`y`", "`q`");
    let later = later_rows();
    let later_q = later.replace("names `z`", "names `q`");
    let refusals: Vec<(&str, Vec<String>, &str)> = vec![
        (
            "a new call in a declared fn",
            site_findings(&one(&[5, 6, 7]), &declared(&[C1, C2])),
            "3 time(s)",
        ),
        (
            "an undeclared fn",
            site_findings(
                &Found::from([(("f.rs".to_string(), "z".to_string()), vec![1])]),
                &Cells::new(),
            ),
            "does not declare",
        ),
        (
            "a declared fn lost its call",
            site_findings(&Found::new(), &declared(&[C1])),
            "calls no integer door",
        ),
        (
            "a header missing a cell",
            header_findings(&header_y, &[C1, C2], RULE),
            "does not name fields's y",
        ),
        (
            "a wrong revision sentence",
            header_findings(SELFTEST_HEADER, &[C1], &[("fields", 3)]),
            "revision sentence",
        ),
        (
            "no paragraph at all",
            header_findings("nothing", &[C1], RULE),
            "is not there",
        ),
        (
            "a row missing a cell",
            row_findings(&rows_y, &[C1, C2], RULE),
            "does not name y",
        ),
        (
            "no row at the rule revision",
            row_findings(SELFTEST_ROWS, &[C1], &[("fields", 3)]),
            "no commented",
        ),
        (
            "a cell born later is NOT excused by the rule revision's row",
            row_findings(&later_q, &[C1, CZ], RULE),
            "revision 4 row does not name z",
        ),
        (
            "a birth revision with no row is a finding",
            row_findings(SELFTEST_ROWS, &[CZ], RULE),
            "no commented `DocumentShape` row for fields revision 4",
        ),
    ];
    expect(
        "a header naming both cells, re-wrapped",
        py_str_list(&header_findings(SELFTEST_HEADER, &[C1, C2], RULE)),
        "[]",
    );
    expect(
        "a row naming both cells",
        py_str_list(&row_findings(SELFTEST_ROWS, &[C1, C2], RULE)),
        "[]",
    );
    expect(
        "a cell born later is found in its own row",
        py_str_list(&row_findings(&later, &[C1, CZ], RULE)),
        "[]",
    );
    for (label, got, needle) in refusals {
        if !got.iter().any(|g| g.contains(needle)) {
            failures.push(format!(
                "{label}: expected a finding containing {}, got {}",
                py_str(needle),
                py_str_list(&got)
            ));
        }
    }
    failures
}

fn selftest() -> Report {
    let failures = selftest_failures();
    let mut report = Report::default();
    if !failures.is_empty() {
        report.out(format!(
            "json-integer-cell selftest: FAIL -- {}",
            failures.len()
        ));
        for f in failures {
            report.out(format!("  {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out("  json-integer-cell selftest: OK");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &JsonIntegerCell;

/// The gate.
pub struct JsonIntegerCell;

impl Gate for JsonIntegerCell {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify json_integer_cell_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return selftest();
        }
        if !argv.is_empty() {
            let mut report = Report::default();
            report.out(format!(
                "json-integer-cell: FAIL -- unknown argument(s) {}; the only option is `--selftest`",
                py_str_list(argv)
            ));
            report.code = 2;
            return report;
        }
        check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "json_integer_cell_gate");
    }

    #[test]
    fn json_integer_cell_selftest_passes() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let report = selftest();
        assert_eq!(report.code, 0);
        assert_eq!(report.stdout, "  json-integer-cell selftest: OK\n");
    }

    #[test]
    fn json_integer_cell_masks_comments_strings_and_test_modules() {
        let mut sites = door_sites(SELFTEST_SRC);
        sites.sort();
        assert_eq!(
            sites_repr(&sites),
            "[('a', 5), ('a', 6), ('b', 14), ('u64_json', 9)]"
        );
        assert_eq!(
            mask("let c = 'x'; let l: &'a str;"),
            "let c = ' '; let l: &'a str;"
        );
        assert_eq!(mask("x /* a /* b */ c */ y"), "x                   y");
    }

    #[test]
    fn json_integer_cell_table_holds_every_cell_once_per_call() {
        let cells: usize = CELLS.iter().map(|(_, _, c)| c.len()).sum();
        assert_eq!(CELLS.len(), 38);
        assert_eq!(cells, 65);
        assert_eq!(table().len(), 38);
        for (_, _, group) in CELLS {
            for c in group.iter() {
                assert!(
                    RULE_REVISION.iter().any(|(d, _)| *d == c.document),
                    "{}",
                    c.document
                );
            }
        }
    }

    #[test]
    fn json_integer_cell_refuses_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = JsonIntegerCell.main(&cx, &["--x".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "json-integer-cell: FAIL -- unknown argument(s) ['--x']; the only option is `--selftest`\n"
        );
    }

    #[test]
    fn json_integer_cell_reads_the_writer_population_as_the_glob_does() {
        assert!(is_writer("crates/wz-capture/src/report.rs"));
        assert!(is_writer("crates/wz-capture/src/x/y.rs"));
        assert!(!is_writer("crates/wz-capture/tests/a.rs"));
        assert!(!is_writer("crates/src/a.rs"));
    }
}
