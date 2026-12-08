// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `replication-fingerprint-recipe`: the storage-replication configuration fingerprint recipe,
//! derived from the pinned zenoh source and from wz's own, compared input by input.
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh replication_fingerprint_recipe_gate`. It is the port of the script of the
//! same name, whose output it gave byte for byte; that script is deleted, and the rule is this
//! file's. The pinned checkout is found by [`crate::gates::upstream_citation_anchor_gate::pinned`],
//! the one resolver.
//!
//! # The rule
//!
//! The storage-replication configuration fingerprint recipe is derived from the pinned zenoh source
//! and from wz's own, and the two are compared input by input, rather than trusted to a literal
//! captured once; the literal the cross-implementation test pins is held to the recipe too. An
//! input one side hashes and the other does not, an order that differs, a literal that no longer
//! matches, or a side the reader cannot find is a finding, never a pass.
//!
//! # Differences from the script
//! 1. The wz source is the corpus's file, where the script reads the disk.
//! 2. A pinned file that is not UTF-8 is read with its invalid bytes replaced, where the script
//!    dies with a traceback.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::rust_comments::strip_comments;
use crate::gates::upstream_citation_anchor_gate::{pinned, Pin};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-storage/src/storage_replication.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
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

/// Where each side's recipe lives, relative to its own root; the upstream paths are composed
/// from segments, as the script composes them, so no literal here reads as a citation.
const UPSTREAM_CONFIG_PARTS: [&str; 5] = [
    "plugins",
    "zenoh-plugin-storage-manager",
    "src",
    "replication",
    "configuration.rs",
];
const UPSTREAM_TRAITS_PARTS: [&str; 4] = ["plugins", "zenoh-backend-traits", "src", "config.rs"];
pub const WZ_REL: &str = "crates/wz-storage/src/storage_replication.rs";

const UPSTREAM_IMPL: &str = "impl Configuration";
const WZ_IMPL: &str = "impl ReplicationConfig";
const RECIPE_FN: &str = "pub fn new(";
const UPSTREAM_STRUCT: &str = "ReplicaConfig";
const WZ_STRUCT: &str = "ReplicationConfig";

/// upstream field -> wz field: required total over the upstream sequence and injective.
pub const RENAME: [(&str, &str); 7] = [
    ("storage_key_expr", "storage_key_expr"),
    ("prefix", "prefix"),
    ("interval", "interval_ms"),
    ("sub_intervals", "sub_intervals"),
    ("hot", "hot"),
    ("warm", "warm"),
    ("propagation_delay", "propagation_delay_ms"),
];

/// The width of `usize` on the host every interop leg runs on.
const USIZE_BYTES: u32 = 8;

/// `to_le_bytes()` widths; an unknown type fails the run.
const WIDTHS: [(&str, u32); 12] = [
    ("u8", 1),
    ("u16", 2),
    ("u32", 4),
    ("u64", 8),
    ("u128", 16),
    ("usize", USIZE_BYTES),
    ("i8", 1),
    ("i16", 2),
    ("i32", 4),
    ("i64", 8),
    ("i128", 16),
    ("isize", USIZE_BYTES),
];

/// The accessors whose return type fixes the width.
const ACCESSOR_WIDTHS: [(&str, u32); 4] = [
    ("as_millis", 16),
    ("as_micros", 16),
    ("as_nanos", 16),
    ("as_secs", 8),
];

const LABEL: &str = "  replication-fingerprint-recipe:";

const DOC: Docstring = r#"R2420 (no register item) — the storage-replication CONFIG FINGERPRINT
recipe, derived from the pinned zenoh source on BOTH sides rather than trusted
to a literal somebody captured once.

The citation is `no register item` in the sense `wz-verify grading_pin_ratchet` uses:
the item this answers for -- unregistered open-debt 675, "move every grading
onto the pin" -- lives in the agent-memory register, which has no store `debt-`
id for `gate_provenance_lint.py` to resolve. It is named in prose here instead.

## The defect, measured

`storage-replication` is graded COMPLETE, and its cross-implementation
FOUNDATION is one literal:

    crates/wz-integration-tests/tests/wz_zenohd_storage_replication.rs
        const ZENOHD_CONFIG_FINGERPRINT: u64 = 3912446778783065544;

Digest and aligner keyexprs embed that hash (`@-digest/<zid>/<fp>`,
`@zid/<zid>/<fp>/aligner`), so wz and a real zenohd MEET only when their
recipes agree; `Digest::diff` returns `None` the instant two configuration
fingerprints differ. The literal's provenance, as that file declared it until
this round, was "captured from a real zenohd 1.5.0" -- and this tree pins
1.10.0 (`scripts/build-zenohd.sh`, enforced by `oracle_pin_gate.py`).

What graded that literal against the pin: NOTHING. Its only reader is an
`#[ignore]`d Layer Z test that needs `target/zenohd`, and the assertion it
makes is

    wz's own recipe  ==  the captured literal

which is green for as long as wz is unchanged, WHATEVER upstream did. Upstream
adding a field to `ReplicaConfig`, reordering two, or widening one moves the
fingerprint a real zenohd publishes and leaves that assertion passing; the two
replicas then never meet, and the leg reports it -- if it runs at all -- as a
convergence timeout, which reads like a flake rather than like a stale claim.
A green check that read nothing is indistinguishable from one that read and
agreed, and this one read only wz.

## HALF OF THIS WAS ALREADY LOCKED, and the round measured which half

`storage_replication.rs` @ `fn config_fingerprint_recipe_matches_zenoh_field_
order` is a running unit test -- not `#[ignore]`d, no zenohd needed -- that
rebuilds the recipe by hand and compares. It works: swapping wz's `hot` and
`warm` updates, an edit that COMPILES and changes only a hash value, reds it
(`running 444 tests`, 1 failed, measured this round on the build machine).

So the first draft of this header was WRONG, and the probe is what said so.
`cargo test` is NOT structurally unable to fail on a recipe drift; the wz half
has had an instrument all along.

What that test cannot do is stated in its own doc comment -- "a recipe lock,
not an independent oracle". BOTH sides of its assertion are wz-authored
literals: a hand-written `h.update(&5u64.to_le_bytes())` sequence checked
against wz's own constructor. An upstream field added, reordered or widened
leaves it GREEN, exactly as it leaves the Layer Z assertion green, because
neither one reads upstream. The lock locks the lock.

⇒ THIS GATE'S SUBJECT IS THE PIN SIDE, and that is the whole of its
non-redundancy. Which also fixes where a control probe belongs: damaging wz
reds this gate AND the test above, so it discriminates nothing; the damage that
only this gate can see is an UPSTREAM-side one, and `--selftest` is the only
place that can be driven, because the pinned checkout is read-only and editing
it to prove a point would be editing the oracle.

## What this gate does instead

It DERIVES the recipe from source, on both sides, and compares the sequences:

  * upstream: the ordered `hasher.update(..)` calls in `Configuration::new`
    (`plugins/zenoh-plugin-storage-manager/src/replication/configuration.rs`
    @ `hasher.update(storage_key_expr.as_bytes())`), with each argument's field
    resolved against `plugins/zenoh-backend-traits/src/config.rs`
    @ `pub struct ReplicaConfig` for its Rust type;
  * wz: the same, in `ReplicationConfig::new`
    (`crates/wz-storage/src/storage_replication.rs`), resolved against
    that function's own signature and its struct.

Three things must hold, element by element and IN ORDER: the same number of
hashed inputs, the same field at each position, and the same hashed BYTE WIDTH
at each position. Order matters because a hash is not commutative; width
matters because `to_le_bytes()` on a `u64` and on a `u128` feed a different
number of bytes for the same value.

⚠ THE RENAME MAP CANNOT CHANGE THE POPULATION. wz spells two fields
`interval_ms` / `propagation_delay_ms` where upstream carries `Duration`s, so
a name correspondence has to be declared somewhere. `RENAME` is therefore
required to be TOTAL over the upstream sequence and INJECTIVE: it may rename a
member, never add or drop one. An upstream field renamed, added or removed
leaves the map non-total and FAILS. That is the opposite of the declared-table
escape hatch this tree keeps finding (R2194), and it is why the map is CHECKED
rather than merely applied.

## The `usize` asymmetry, stated rather than hidden

Upstream hashes `replica_config.sub_intervals`, and at the pin that field is
`usize` (`plugins/zenoh-backend-traits/src/config.rs` @ `pub sub_intervals`).
wz hashes a `u64`. Those agree on an LP64 host and NOWHERE else: against a
32-bit zenohd the two fingerprints differ and the replicas never meet. wz's
choice is the portable one -- its own width does not move with the target --
and `ReplicationConfig::new` already says so in prose. `USIZE_BYTES` below is
that assumption made load-bearing and NAMED, not an exemption: it is the width
of the host every interop leg in this tree runs on, and a type this gate does
not know FAILS the run rather than being guessed at.

## A gate that cannot measure must not report green

Four ways this refuses instead of passing, which is the rule its
checkout-reading siblings follow (`wz-verify serde_format_surface_gate`,
`upstream_citation_anchor_gate.py`):

  * no pinned checkout is reachable                        -> rc 2;
  * a file the derivation needs is missing there           -> rc 2;
  * either derived sequence is EMPTY                       -> rc 1;
  * an argument expression cannot be PLACED                -> rc 1.

The last one is the load-bearing one. A parser that silently skips the
expression it does not understand reports a SHORTER sequence, and a short
sequence can agree with a short one on the other side -- so an unrecognised
form is a failure OF THE GATE and is reported as such, never dropped.
"#;

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")
    .help("drive the gate over a synthetic pin; needs no checkout")])
.description(DOC);

const IDENT: &str = r"[A-Za-z_][A-Za-z0-9_]*";

static STRUCT_FIELD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?({IDENT})\s*:\s*([^,\n]+),"),
        pyre::M,
    )
});
static PARAM: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"({IDENT})\s*:\s*([^,\n]+)"), pyre::NONE));
static UPDATE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bhasher\s*\.\s*update\s*\(", pyre::NONE));
static AS_BYTES: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?:[\w.]*\.)?({IDENT})\s*\.\s*as_bytes\s*\(\s*\)"),
        pyre::NONE,
    )
});
static CAST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\(\s*({IDENT})\s+as\s+({IDENT})\s*\)\s*\.\s*to_le_bytes\s*\(\s*\)"),
        pyre::NONE,
    )
});
static ACCESSOR: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?:[\w.]*\.)?({IDENT})\s*\.\s*({IDENT})\s*\(\s*\)\s*\.\s*to_le_bytes\s*\(\s*\)"),
        pyre::NONE,
    )
});
static FIELD_BYTES: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?:[\w.]*\.)?({IDENT})\s*\.\s*to_le_bytes\s*\(\s*\)"),
        pyre::NONE,
    )
});

fn upstream_config_rel() -> String {
    UPSTREAM_CONFIG_PARTS.join("/")
}

fn upstream_traits_rel() -> String {
    UPSTREAM_TRAITS_PARTS.join("/")
}

fn lookup(table: &[(&str, u32)], key: &str) -> Option<u32> {
    table.iter().find(|(k, _)| *k == key).map(|(_, w)| *w)
}

/// The `{ .. }` body of the first `marker` in `src`, brace-counted.
fn balanced_body<'s>(src: &'s str, marker: &str) -> Option<&'s str> {
    let at = src.find(marker)?;
    let open_at = at + src[at..].find('{')?;
    let mut depth = 0;
    for (i, b) in src.bytes().enumerate().skip(open_at) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&src[open_at..=i]);
            }
        }
    }
    None
}

/// The body of `new` inside `impl_marker`'s block.
pub fn recipe_body<'s>(src: &'s str, impl_marker: &str) -> Option<&'s str> {
    balanced_body(balanced_body(src, impl_marker)?, RECIPE_FN)
}

/// `{field: rust type}` from a struct's fields and a constructor's parameters, a name with two
/// different types recorded as a conflict.
pub fn field_types(src: &str, name: &str, params: Option<&str>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    fn put(out: &mut Vec<(String, String)>, name: &str, ty: String) {
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = ty,
            None => out.push((name.to_string(), ty)),
        }
    }
    if let Some(body) = balanced_body(src, &format!("struct {name}")) {
        for m in STRUCT_FIELD.finditer(body) {
            put(&mut out, m.g(1), py::strip(m.g(2)).to_string());
        }
    }
    if let Some(params) = params.filter(|p| !p.is_empty()) {
        for m in PARAM.finditer(params) {
            let ty = py::strip(m.g(2)).to_string();
            let prior = out
                .iter()
                .find(|(n, _)| n == m.g(1))
                .map(|(_, t)| t.clone());
            match prior {
                Some(prior) if prior != ty => {
                    put(&mut out, m.g(1), format!("<conflict {prior} / {ty}>"))
                }
                _ => put(&mut out, m.g(1), ty),
            }
        }
    }
    out
}

/// The parameter list text of `new` inside `impl_marker`'s block.
fn params<'s>(src: &'s str, impl_marker: &str) -> &'s str {
    let Some(block) = balanced_body(src, impl_marker) else {
        return "";
    };
    let Some(at) = block.find(RECIPE_FN) else {
        return "";
    };
    match block[at..].find(')') {
        Some(k) if at + k > 0 => &block[at + RECIPE_FN.len()..at + k],
        _ => "",
    }
}

/// Every `hasher.update(<arg>)` argument, in source order, paren-balanced.
pub fn update_args(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for m in UPDATE.finditer(body) {
        let i = m.end() - 1;
        let mut depth = 0;
        for (j, b) in body.bytes().enumerate().skip(i) {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    out.push(&body[i + 1..j]);
                    break;
                }
            }
        }
    }
    out
}

/// The width one hashed input feeds: a byte run, or a fixed number of bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Bytes,
    Fixed(u32),
}

/// One hashed input: its field and its width.
pub type Input = (String, Width);

/// `f"{f}:{w}"` of one input, as `_render` writes it.
fn rendered(input: &Input) -> String {
    match input.1 {
        Width::Bytes => format!("{}:bytes", input.0),
        Width::Fixed(n) => format!("{}:{n}B", input.0),
    }
}

fn render(seq: &[Input]) -> String {
    seq.iter().map(rendered).collect::<Vec<_>>().join(", ")
}

/// `repr()` of an input tuple, or `None`.
fn repr(input: Option<&Input>) -> String {
    match input {
        None => "None".to_string(),
        Some((field, Width::Bytes)) => format!("({}, 'bytes')", py::py_repr_str(field)),
        Some((field, Width::Fixed(n))) => format!("({}, {n})", py::py_repr_str(field)),
    }
}

/// The ordered `(field, width)` sequence a recipe body hashes, and the argument expressions
/// that could not be placed.
pub fn hashed_inputs(body: &str, types: &[(String, String)]) -> (Vec<Input>, Vec<String>) {
    let mut seq = Vec::new();
    let mut unplaced = Vec::new();
    for arg in update_args(body) {
        let joined = py::split_ws(arg).join(" ");
        let expr = py::strip(py::strip(&joined).trim_start_matches('&'));
        if let Some(m) = AS_BYTES.fullmatch(expr) {
            seq.push((m.g(1).to_string(), Width::Bytes));
            continue;
        }
        if let Some(m) = CAST.fullmatch(expr) {
            match lookup(&WIDTHS, m.g(2)) {
                Some(w) => seq.push((m.g(1).to_string(), Width::Fixed(w))),
                None => unplaced.push(format!("{expr}  (cast to unknown type `{}`)", m.g(2))),
            }
            continue;
        }
        if let Some(m) = ACCESSOR.fullmatch(expr) {
            match lookup(&ACCESSOR_WIDTHS, m.g(2)) {
                Some(w) => seq.push((m.g(1).to_string(), Width::Fixed(w))),
                None => unplaced.push(format!("{expr}  (unknown accessor `{}`)", m.g(2))),
            }
            continue;
        }
        if let Some(m) = FIELD_BYTES.fullmatch(expr) {
            let ty = types
                .iter()
                .find(|(n, _)| n == m.g(1))
                .map(|(_, t)| t.as_str());
            match ty.and_then(|t| lookup(&WIDTHS, t)) {
                Some(w) => seq.push((m.g(1).to_string(), Width::Fixed(w))),
                None => unplaced.push(format!(
                    "{expr}  (field `{}` has type `{}`)",
                    m.g(1),
                    ty.unwrap_or("None")
                )),
            }
            continue;
        }
        unplaced.push(expr.to_string());
    }
    (seq, unplaced)
}

/// `(exit code, report lines)` for one pair of sources.
pub fn grade(up_config: &str, up_traits: &str, wz_src: &str) -> (u8, Vec<String>) {
    let up_config = strip_comments(up_config, true);
    let up_traits = strip_comments(up_traits, true);
    let wz_src = strip_comments(wz_src, true);
    let mut out = Vec::new();

    let up_body = recipe_body(&up_config, UPSTREAM_IMPL).filter(|b| !b.is_empty());
    let wz_body = recipe_body(&wz_src, WZ_IMPL).filter(|b| !b.is_empty());
    let Some(up_body) = up_body else {
        out.push(format!(
            "{LABEL} FAIL -- no `{UPSTREAM_IMPL}` / `{RECIPE_FN}` body in the pinned {}; nothing was derived upstream.",
            upstream_config_rel()
        ));
        return (1, out);
    };
    let Some(wz_body) = wz_body else {
        out.push(format!(
            "{LABEL} FAIL -- no `{WZ_IMPL}` / `{RECIPE_FN}` body in {WZ_REL}; nothing was derived on the wz side."
        ));
        return (1, out);
    };

    let up_types = field_types(
        &up_traits,
        UPSTREAM_STRUCT,
        Some(params(&up_config, UPSTREAM_IMPL)),
    );
    let wz_types = field_types(&wz_src, WZ_STRUCT, Some(params(&wz_src, WZ_IMPL)));
    let (up_seq, up_bad) = hashed_inputs(up_body, &up_types);
    let (wz_seq, wz_bad) = hashed_inputs(wz_body, &wz_types);

    for (side, bad) in [("upstream", &up_bad), ("wz", &wz_bad)] {
        if !bad.is_empty() {
            out.push(format!(
                "{LABEL} FAIL -- {} {side} `hasher.update` argument(s) could not be PLACED, so the derived sequence is short and would agree with a short one: {}",
                bad.len(),
                bad.join(" | ")
            ));
            return (1, out);
        }
    }

    if up_seq.is_empty() || wz_seq.is_empty() {
        out.push(format!(
            "{LABEL} FAIL -- a derived sequence is EMPTY (upstream {}, wz {}). A recipe of nothing agrees with everything; this is a reader that has stopped reading.",
            up_seq.len(),
            wz_seq.len()
        ));
        return (1, out);
    }

    let targets: BTreeSet<&str> = RENAME.iter().map(|(_, to)| *to).collect();
    if targets.len() != RENAME.len() {
        out.push(format!(
            "{LABEL} FAIL -- the rename map is not INJECTIVE, so it can fold two upstream inputs onto one wz input."
        ));
        return (1, out);
    }

    let renamed = |field: &str| {
        RENAME
            .iter()
            .find(|(from, _)| *from == field)
            .map(|(_, to)| *to)
    };
    let missing: BTreeSet<&str> = up_seq
        .iter()
        .map(|(f, _)| f.as_str())
        .filter(|&f| renamed(f).is_none())
        .collect();
    if !missing.is_empty() {
        out.push(format!(
            "{LABEL} FAIL -- the rename map is not TOTAL over the pin's recipe: {} is hashed upstream with no wz counterpart declared. Upstream moved, so the captured `ZENOHD_CONFIG_FINGERPRINT` no longer describes what a real zenohd publishes.",
            missing.into_iter().collect::<Vec<_>>().join(", ")
        ));
        return (1, out);
    }

    let mapped: Vec<Input> = up_seq
        .iter()
        .map(|(f, w)| (renamed(f).unwrap_or_default().to_string(), *w))
        .collect();
    if mapped != wz_seq {
        out.push(format!(
            "{LABEL} FAIL -- the recipes DIVERGE at the pin. wz and a real zenohd meet only on an EQUAL configuration fingerprint, so this is the digest exchange itself and not a cosmetic difference."
        ));
        out.push(format!(
            "{LABEL}   pin (renamed to wz spelling): {}",
            render(&mapped)
        ));
        out.push(format!(
            "{LABEL}   wz                          : {}",
            render(&wz_seq)
        ));
        for i in 0..mapped.len().max(wz_seq.len()) {
            let (want, got) = (mapped.get(i), wz_seq.get(i));
            if want != got {
                out.push(format!(
                    "{LABEL}   first divergence at position {i}: pin {} vs wz {}",
                    repr(want),
                    repr(got)
                ));
                break;
            }
        }
        return (1, out);
    }

    let used: BTreeSet<&str> = up_seq.iter().map(|(f, _)| f.as_str()).collect();
    let unused: BTreeSet<&str> = RENAME
        .iter()
        .map(|(from, _)| *from)
        .filter(|f| !used.contains(f))
        .collect();
    out.push(format!(
        "{LABEL} OK -- {} hashed input(s), same field and same byte width in the same order on both sides: {}",
        up_seq.len(),
        render(&wz_seq)
    ));
    if !unused.is_empty() {
        out.push(format!(
            "{LABEL} note -- {} rename row(s) the pin's recipe does not use ({}); harmless, but they grade nothing.",
            unused.len(),
            unused.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    (0, out)
}

pub const FIXTURE_TRAITS: &str = "\npub struct ReplicaConfig {\n    pub interval: Duration,\n    pub sub_intervals: usize,\n    pub hot: u64,\n    pub warm: u64,\n    pub propagation_delay: Duration,\n}\n";

pub const FIXTURE_UPSTREAM: &str = "\nimpl Deref for Configuration {\n    pub fn new(decoy: u8) -> Self { let mut hasher = X::default(); hasher.update(&decoy.to_le_bytes()); }\n}\nimpl Configuration {\n    pub fn new(\n        storage_key_expr: OwnedKeyExpr,\n        prefix: Option<OwnedKeyExpr>,\n        replica_config: ReplicaConfig,\n    ) -> Self {\n        let mut hasher = xxhash_rust::xxh3::Xxh3::default();\n        hasher.update(storage_key_expr.as_bytes());\n        if let Some(prefix) = &prefix {\n            hasher.update(prefix.as_bytes());\n        }\n        hasher.update(&replica_config.interval.as_millis().to_le_bytes());\n        hasher.update(&replica_config.sub_intervals.to_le_bytes());\n        hasher.update(&replica_config.hot.to_le_bytes());\n        hasher.update(&replica_config.warm.to_le_bytes());\n        hasher.update(&replica_config.propagation_delay.as_millis().to_le_bytes());\n    }\n}\n";

/// The selftest's rows, `(name, got, want)`, over the live wz source.
pub fn selftest_rows(wz_src: &str) -> Vec<(&'static str, u8, u8)> {
    let mut rows = Vec::new();
    let rc = |up: &str, traits: &str, wz: &str| grade(up, traits, wz).0;

    rows.push((
        "the synthetic pin agrees with the live wz recipe",
        rc(FIXTURE_UPSTREAM, FIXTURE_TRAITS, wz_src),
        0,
    ));
    let grown = FIXTURE_UPSTREAM
        .replace(
            "        hasher.update(&replica_config.hot.to_le_bytes());",
            "        hasher.update(&replica_config.hot.to_le_bytes());\n        hasher.update(&replica_config.novel.to_le_bytes());",
        )
        .replace("    pub hot: u64,", "    pub hot: u64,\n    pub novel: u64,");
    let grown_traits = FIXTURE_TRAITS.replace(
        "    pub hot: u64,",
        "    pub hot: u64,\n    pub novel: u64,",
    );
    rows.push((
        "an upstream field ADDED must FAIL",
        rc(&grown, &grown_traits, wz_src),
        1,
    ));
    let swapped = FIXTURE_UPSTREAM.replace(
        "        hasher.update(&replica_config.hot.to_le_bytes());\n        hasher.update(&replica_config.warm.to_le_bytes());",
        "        hasher.update(&replica_config.warm.to_le_bytes());\n        hasher.update(&replica_config.hot.to_le_bytes());",
    );
    rows.push((
        "an upstream field REORDERED must FAIL",
        rc(&swapped, FIXTURE_TRAITS, wz_src),
        1,
    ));
    let widened_traits = FIXTURE_TRAITS.replace("    pub hot: u64,", "    pub hot: u128,");
    rows.push((
        "an upstream field WIDENED must FAIL",
        rc(FIXTURE_UPSTREAM, &widened_traits, wz_src),
        1,
    ));
    let shrunk = FIXTURE_UPSTREAM.replace(
        "        hasher.update(&replica_config.warm.to_le_bytes());\n",
        "",
    );
    rows.push((
        "an upstream field DROPPED must FAIL",
        rc(&shrunk, FIXTURE_TRAITS, wz_src),
        1,
    ));
    let unknown_traits = FIXTURE_TRAITS.replace("    pub hot: u64,", "    pub hot: Newtype,");
    rows.push((
        "an UNPLACEABLE upstream argument must FAIL",
        rc(FIXTURE_UPSTREAM, &unknown_traits, wz_src),
        1,
    ));
    rows.push((
        "an EMPTY upstream recipe must FAIL",
        rc(
            &FIXTURE_UPSTREAM.replace("hasher.update", "other.update"),
            FIXTURE_TRAITS,
            wz_src,
        ),
        1,
    ));
    rows.push((
        "an EMPTY wz recipe must FAIL",
        rc(
            FIXTURE_UPSTREAM,
            FIXTURE_TRAITS,
            &wz_src.replace("hasher.update", "other.update"),
        ),
        1,
    ));
    rows.push((
        "the decoy constructor must not be read as the recipe",
        rc(
            &FIXTURE_UPSTREAM.replace("impl Configuration {", "impl Other {"),
            FIXTURE_TRAITS,
            wz_src,
        ),
        1,
    ));
    let wz_widened = wz_src.replace(
        "hasher.update(&sub_intervals.to_le_bytes());",
        "hasher.update(&(sub_intervals as u128).to_le_bytes());",
    );
    rows.push((
        "a wz WIDENING must FAIL",
        rc(FIXTURE_UPSTREAM, FIXTURE_TRAITS, &wz_widened),
        1,
    ));
    let prosed = wz_src.replacen(
        "impl ReplicationConfig {",
        "impl ReplicationConfig {\n    /// @ `let opened = {`\n    const OPENED: &str = \"{\";\n",
        1,
    );
    rows.push((
        "a brace in a comment or a literal must not hide the recipe",
        rc(FIXTURE_UPSTREAM, FIXTURE_TRAITS, &prosed),
        0,
    ));
    rows
}

fn wz_source(corpus: &Corpus) -> Option<String> {
    corpus.text(WZ_REL).ok().flatten().map(String::from)
}

/// The script's `--selftest`.
pub fn selftest(corpus: Option<&Corpus>) -> Report {
    let mut report = Report::default();
    let Some(wz_src) = corpus.and_then(wz_source) else {
        report.out(format!(
            "{LABEL} SELFTEST FAIL -- wz source missing at {WZ_REL}"
        ));
        report.code = 1;
        return report;
    };
    let rows = selftest_rows(&wz_src);
    let mut bad = 0;
    for (name, got, want) in &rows {
        let ok = got == want;
        if !ok {
            bad += 1;
        }
        let mark = if ok { "ok  " } else { "FAIL" };
        report.out(format!(
            "{LABEL} selftest: {mark} {name} (rc={got}, want {want})"
        ));
    }
    if bad > 0 {
        report.out(format!("{LABEL} SELFTEST FAILED -- {bad} row(s)"));
        report.code = 1;
        return report;
    }
    report.out(format!("{LABEL} selftest ok -- {} row(s)", rows.len()));
    report
}

/// The run against a pinned checkout, or none.
pub fn run(wz_src: Option<&str>, pin: Option<&Pin>) -> Report {
    let mut report = Report::default();
    let Some(wz_src) = wz_src else {
        report.out(format!(
            "{LABEL} FAIL -- wz source missing at {WZ_REL}, so NOTHING was graded."
        ));
        report.code = 2;
        return report;
    };
    let Some(pin) = pin else {
        report.out(format!(
            "{LABEL} FAIL -- no pinned zenoh checkout is reachable, so NOTHING was graded. Provision one (scripts/build-zenohd.sh) or point ZENOHD_SRC at a checkout of the pinned tag."
        ));
        report.code = 2;
        return report;
    };
    let (config_rel, traits_rel) = (upstream_config_rel(), upstream_traits_rel());
    for rel in [&config_rel, &traits_rel] {
        if !pin.is_file(rel) {
            report.out(format!(
                "{LABEL} FAIL -- the pinned checkout at {} has no {rel}, so the upstream recipe could not be read. The storage plugin needs a DELIBERATE checkout; no build provisions it (CLAUDE.md, External references).",
                pin.shown()
            ));
            report.code = 2;
            return report;
        }
    }
    let (rc, lines) = grade(&pin.text(&config_rel), &pin.text(&traits_rel), wz_src);
    for line in lines {
        report.out(line);
    }
    report.out(format!("{LABEL} pin = {}", pin.shown()));
    report.code = rc;
    report
}

/// The gate.
pub struct ReplicationFingerprintRecipeGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ReplicationFingerprintRecipeGate;

impl Gate for ReplicationFingerprintRecipeGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify replication_fingerprint_recipe_gate")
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

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        let wz_src = cx.corpus().ok().and_then(wz_source);
        let pin = pinned(cx).ok().flatten();
        run(wz_src.as_deref(), pin.as_ref())
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx.corpus().ok())
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match CLI.parse(prog(self), argv) {
            Err(stop) => stop.into(),
            Ok(args) if args.flag("selftest") => self.selftest(cx),
            Ok(_) => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "replication_fingerprint_recipe_gate");
    }

    /// A wz side shaped as `ReplicationConfig::new` is: its own parameters, `u64` throughout.
    const WZ_SAMPLE: &str = "pub struct ReplicationConfig {\n    pub fingerprint: u64,\n}\nimpl ReplicationConfig {\n    pub fn other() -> Self { todo!() }\n    pub fn new(\n        storage_key_expr: &str,\n        prefix: Option<&str>,\n        interval_ms: u64,\n        sub_intervals: u64,\n        hot: u64,\n        warm: u64,\n        propagation_delay_ms: u64,\n    ) -> Self {\n        let mut hasher = Xxh3::default();\n        hasher.update(storage_key_expr.as_bytes());\n        if let Some(prefix) = prefix {\n            hasher.update(prefix.as_bytes());\n        }\n        hasher.update(&(interval_ms as u128).to_le_bytes());\n        hasher.update(&sub_intervals.to_le_bytes());\n        hasher.update(&hot.to_le_bytes());\n        hasher.update(&warm.to_le_bytes());\n        hasher.update(&(propagation_delay_ms as u128).to_le_bytes());\n        todo!()\n    }\n}\n";

    #[test]
    fn replication_fingerprint_recipe_gate_selftest_rows_hold_on_a_sample_wz_side() {
        let rows = selftest_rows(WZ_SAMPLE);
        assert_eq!(rows.len(), 11);
        for (name, got, want) in rows {
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn replication_fingerprint_recipe_gate_grades_the_sample_ok_with_its_rendering() {
        let (rc, lines) = grade(FIXTURE_UPSTREAM, FIXTURE_TRAITS, WZ_SAMPLE);
        assert_eq!(rc, 0, "{lines:?}");
        assert_eq!(
            lines,
            ["  replication-fingerprint-recipe: OK -- 7 hashed input(s), same field and same byte width in the same order on both sides: storage_key_expr:bytes, prefix:bytes, interval_ms:16B, sub_intervals:8B, hot:8B, warm:8B, propagation_delay_ms:16B"]
        );
    }

    #[test]
    fn replication_fingerprint_recipe_gate_names_the_first_divergence_as_python_reprs_it() {
        let widened = FIXTURE_TRAITS.replace("    pub hot: u64,", "    pub hot: u128,");
        let (rc, lines) = grade(FIXTURE_UPSTREAM, &widened, WZ_SAMPLE);
        assert_eq!(rc, 1);
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  replication-fingerprint-recipe:   first divergence at position 4: pin ('hot', 16) vs wz ('hot', 8)")
        );
    }

    #[test]
    fn replication_fingerprint_recipe_gate_refuses_to_grade_without_a_checkout() {
        let report = run(Some(WZ_SAMPLE), None);
        assert_eq!(report.code, 2);
        assert!(report
            .stdout
            .starts_with("  replication-fingerprint-recipe: FAIL -- no pinned zenoh checkout"));
        assert_eq!(run(None, None).code, 2);
    }

    #[test]
    fn replication_fingerprint_recipe_gate_reports_an_unknown_field_type_as_python_does() {
        let (seq, bad) = hashed_inputs("{ hasher.update(&x.to_le_bytes()); }", &[]);
        assert!(seq.is_empty());
        assert_eq!(bad, ["x.to_le_bytes()  (field `x` has type `None`)"]);
    }
}
