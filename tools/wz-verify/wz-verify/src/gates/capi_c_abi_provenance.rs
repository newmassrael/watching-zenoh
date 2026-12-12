// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `capi-c-abi-provenance`: every api-compat-c footprint is attributed to upstream's own
//! declaration, and every one that moves across the arms derives to upstream's own number.
//!
//! The gate the api-compat-c job of CI and Layers C0 and C1cc of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh capi_c_abi_provenance`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's. The
//! crate's two source files are read through the corpus when they are under the root; the generator
//! tables (the `zenoh-c-opaque-tables` test fixture, linked under the artifact root,
//! `pylib::artifact_root`) and zenoh-c's opaque-type source (the `zenoh-c` fixture's, outside the
//! tree) are read from the disk, as the script read them.
//!
//! # The rule
//!
//! Every api-compat-c footprint is attributed to upstream's own declaration. The origin table
//! covers exactly the layout names of `abi.rs`; every row claiming an upstream Rust type agrees
//! with upstream's `get_opaque_type_data!` declaration; and every type whose footprint moves across
//! the four feature arms has a composition row that evaluates to upstream's own number on each arm,
//! the moving population derived from upstream's generated tables. An empty population on any of
//! the three is a failure.
//!
//! # Differences from the script
//! 1. A crate source under the root that is not a file of the corpus (an ignored file) is
//!    absent here (`pylib::test_sources`, difference 1); a file that is not UTF-8 is read with
//!    its invalid bytes replaced, where the script stops on the two crate sources.
//! 2. A composition term with an axis other than `shm` and `unstable` panics, where the script
//!    stops on the `ValueError` it raises.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::artifact_root;
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-capi-c/src/abi.rs",
        "crates/wz-capi-c/src/abi_origin.rs",
    ],
    env: &["WZ_ARTIFACT_ROOT", "WZ_ZENOH_C_REF"],
    outside: &[
        "the generator tables and zenoh-c's opaque-type source",
        "the location of the tree",
    ],
};

/// What the gate reads from the disk outside the tree's files: the generator tables, a product
/// of the tree, and zenoh-c's opaque-type source, outside it.
const PRODUCTS: &str = "the generator tables and zenoh-c's opaque-type source";

/// `get_opaque_type_data!(<rust type expr>, <c name>);`, possibly across lines.
static UPSTREAM_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"get_opaque_type_data!\(\s*(.+?)\s*,\s*(\w+)\s*\)\s*;",
        pyre::S,
    )
});
static SIZE_RECORD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"type: (\w+), align: (\d+), size: (\d+)", pyre::NONE));
static PAIR: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)"#,
        pyre::NONE,
    )
});
static LAYOUT_TABLE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub const WZ_CAPI_C_LAYOUT_NAMES_\w+: &\[&str\] = &\[",
        pyre::NONE,
    )
});
static EMPTY_TABLE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s*\];", pyre::NONE));
static COLUMN_ZERO_END: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\];", pyre::M));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));

const ARMS: [&str; 4] = ["nounstable", "unstable", "nounstable-shm", "unstable-shm"];

/// Arm -> c name -> size.
type Tables = BTreeMap<String, BTreeMap<String, i64>>;

/// A file by its path, or none when it is absent.
type Reader<'a> = &'a dyn Fn(&str) -> Option<String>;

fn die(report: &mut Report, msg: &str) {
    report.err(format!("[capi-c-abi-provenance] FAIL \u{2014} {msg}"));
}

fn say(report: &mut Report, msg: &str) {
    report.out(format!("[capi-c-abi-provenance] {msg}"));
}

/// `{c_name: upstream rust type expression}` from zenoh-c's own generator.
fn upstream_origins(text: &str) -> BTreeMap<String, String> {
    UPSTREAM_DECL
        .finditer(text)
        .iter()
        .map(|m| (m.g(2).to_string(), py::split_ws(m.g(1)).join(" ")))
        .collect()
}

/// `{arm: {c_name: size}}` from the four generator stderr files.
fn arm_tables(read: Reader, directory: &str) -> Tables {
    let mut out = Tables::new();
    for arm in ARMS {
        let Some(text) = read(&artifact_root::pure_join(
            directory,
            &format!("{arm}.stderr"),
        )) else {
            continue;
        };
        let mut table = BTreeMap::new();
        for m in SIZE_RECORD.finditer(&text) {
            table.insert(m.g(1).to_string(), m.g(3).parse().unwrap_or(0));
        }
        if !table.is_empty() {
            out.insert(arm.to_string(), table);
        }
    }
    out
}

/// The `(&str, &str)` rows of a named Rust slice constant.
fn rust_pairs(text: &str, const_name: &str) -> Option<Vec<(String, String)>> {
    let table = Re::new(
        &format!(r"pub const {const_name}: &\[\(&str, &str\)\] = &\[(.*?)\n\];"),
        pyre::S,
    );
    let m = table.search(text)?;
    Some(
        PAIR.finditer(m.g(1))
            .iter()
            .map(|p| (p.g(1).to_string(), p.g(2).to_string()))
            .collect(),
    )
}

/// The union of the three `WZ_CAPI_C_LAYOUT_NAMES_*` tables, both `#[cfg]` arms of each.
fn layout_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for m in LAYOUT_TABLE.finditer(text) {
        let rest = &text[m.end()..];
        if EMPTY_TABLE.match_(rest).is_some() {
            continue;
        }
        let opening_line = rest.split('\n').next().unwrap_or(rest);
        if let Some(end) = opening_line.find("];") {
            names.extend(QUOTED.findall(&opening_line[..end]));
            continue;
        }
        let Some(end) = COLUMN_ZERO_END.search(rest) else {
            continue;
        };
        names.extend(QUOTED.findall(&rest[..end.start()]));
    }
    names
}

fn arm_has(arm: &str, axis: &str) -> bool {
    match axis {
        "shm" => arm.ends_with("-shm"),
        "unstable" => !arm.starts_with("nounstable"),
        other => panic!("ValueError: {other}"),
    }
}

/// One composition expression on one arm, or none if a term is a type the arm's table does
/// not describe.
fn evaluate(expr: &str, arm: &str, table: &BTreeMap<String, i64>) -> Option<i64> {
    let mut total = 0;
    for term in expr.split('+') {
        let term = py::strip(term);
        let (head, axis) = term.split_once('@').unwrap_or((term, ""));
        let (head, axis) = (py::strip(head), py::strip(axis));
        if !axis.is_empty() && !arm_has(arm, axis) {
            continue;
        }
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
            total += head.parse::<i64>().unwrap_or(0);
        } else {
            total += table.get(head)?;
        }
    }
    Some(total)
}

/// The three checks; their verdict.
fn check(
    report: &mut Report,
    origin_rows: &[(String, String)],
    composition_rows: &[(String, String)],
    declared: &[String],
    upstream: &BTreeMap<String, String>,
    tables: &Tables,
) -> u8 {
    let mut rc = 0;

    let origin_names: Vec<&str> = origin_rows.iter().map(|(n, _)| n.as_str()).collect();
    if declared.is_empty() {
        die(
            report,
            "the crate declares NO layout names; nothing to attribute.",
        );
        return 1;
    }
    if origin_names.is_empty() {
        die(
            report,
            "WZ_CAPI_C_ABI_ORIGIN is empty; every footprint is unattributed.",
        );
        return 1;
    }
    let declared_set: BTreeSet<&str> = declared.iter().map(String::as_str).collect();
    let origin_set: BTreeSet<&str> = origin_names.iter().copied().collect();
    let missing: Vec<&str> = declared_set.difference(&origin_set).copied().collect();
    let extra: Vec<&str> = origin_set.difference(&declared_set).copied().collect();
    for n in &missing {
        report.err(format!(
            "  UNATTRIBUTED {n}: declared in a layout table, no origin row"
        ));
    }
    for n in &extra {
        report.err(format!(
            "  ORPHAN ORIGIN {n}: origin row for a name no layout table declares"
        ));
    }
    if !missing.is_empty() || !extra.is_empty() {
        rc = 1;
    }
    say(
        report,
        &format!(
            "name set: {} declared footprint(s), {} origin row(s), {} unattributed, {} orphan",
            declared.len(),
            origin_names.len(),
            missing.len(),
            extra.len()
        ),
    );

    if upstream.is_empty() {
        die(
            report,
            "upstream declared NO opaque types; the origin table has nothing \
             to be checked against, and calling that agreement would be vacuous.",
        );
        return 1;
    }
    let (mut claimed, mut disagreed, mut classified) = (0, 0, 0);
    for (name, origin) in origin_rows {
        if origin.starts_with('@') {
            if origin != "@transparent" && origin != "@synthetic" {
                report.err(format!("  UNKNOWN CLASS {name}: {origin}"));
                rc = 1;
                continue;
            }
            classified += 1;
            if let Some(declared_as) = upstream.get(name) {
                report.err(format!(
                    "  MISCLASSIFIED {name}: marked {origin}, but upstream's \
                     opaque generator DOES declare it as {declared_as}"
                ));
                rc = 1;
            }
            continue;
        }
        claimed += 1;
        match upstream.get(name) {
            None => {
                report.err(format!(
                    "  NO UPSTREAM DECL {name}: claims origin {}, which \
                     upstream's opaque generator does not declare at all",
                    py::py_repr_str(origin)
                ));
                disagreed += 1;
                rc = 1;
            }
            Some(theirs) if theirs != origin => {
                report.err(format!(
                    "  ORIGIN MISMATCH {name}: crate says {}, upstream declares {}",
                    py::py_repr_str(origin),
                    py::py_repr_str(theirs)
                ));
                disagreed += 1;
                rc = 1;
            }
            Some(_) => {}
        }
    }
    if claimed == 0 {
        die(
            report,
            "no row claims an upstream origin; every footprint was classified \
             away, which is the shape this gate refuses.",
        );
        rc = 1;
    }
    say(
        report,
        &format!(
            "origin: {claimed} row(s) checked against upstream's own declaration, \
             {classified} classified (@transparent / @synthetic, checked absent \
             from it), {disagreed} disagree"
        ),
    );

    if tables.len() != ARMS.len() {
        let present: Vec<&String> = tables.keys().collect();
        die(
            report,
            &format!(
                "only {} of {} generator tables are present ({}); the moving-type population \
                 is derived from all four and a partial derivation would under-report it.",
                tables.len(),
                ARMS.len(),
                py_str_list(&present)
            ),
        );
        return 1;
    }
    let mut moving: BTreeSet<&str> = BTreeSet::new();
    for name in declared {
        let sizes: BTreeSet<i64> = tables
            .values()
            .filter_map(|table| table.get(name).copied())
            .collect();
        if sizes.len() > 1 {
            moving.insert(name);
        }
    }
    let composed: BTreeSet<&str> = composition_rows.iter().map(|(n, _)| n.as_str()).collect();
    if moving.is_empty() {
        die(
            report,
            "NO declared type moves across the four arms. Upstream's tables \
             make the two axes independent, so an empty population means the \
             tables were not read, not that nothing moves.",
        );
        return 1;
    }
    for n in moving.difference(&composed) {
        report.err(format!(
            "  UNCOMPOSED {n}: its footprint moves across the arms and no \
             WZ_CAPI_C_ABI_COMPOSITION row says why"
        ));
        rc = 1;
    }
    for n in composed.difference(&moving) {
        report.err(format!(
            "  STATIC COMPOSITION {n}: composed, but upstream's tables give \
             it one size on every arm it exists on"
        ));
        rc = 1;
    }
    let mut bad = 0;
    for (name, expr) in composition_rows {
        for (arm, table) in tables {
            let Some(want) = table.get(name) else {
                continue;
            };
            match evaluate(expr, arm, table) {
                None => {
                    report.err(format!(
                        "  UNEVALUABLE {name} on {arm}: {} names a type \
                         that arm's table does not describe",
                        py::py_repr_str(expr)
                    ));
                    bad += 1;
                    rc = 1;
                }
                Some(got) if got != *want => {
                    report.err(format!(
                        "  COMPOSITION MISMATCH {name} on {arm}: {expr} = {got}, \
                         upstream says {want}"
                    ));
                    bad += 1;
                    rc = 1;
                }
                Some(_) => {}
            }
        }
    }
    say(
        report,
        &format!(
            "composition: {} type(s) move across the arms, \
             {} row(s) evaluated on {} arm(s), {bad} disagree",
            moving.len(),
            composition_rows.len(),
            tables.len()
        ),
    );
    if rc == 0 {
        say(
            report,
            "OK \u{2014} every footprint is attributed to upstream's own declaration \
             and every moving one derives to upstream's own number.",
        );
    }
    rc
}

/// The inputs read, then [`check`]; `source` reads the crate's files, `product` the rest.
fn run(
    report: &mut Report,
    source: Reader,
    product: Reader,
    opaque_types: &str,
    tables_dir: &str,
    crate_src: &str,
) -> u8 {
    let Some(upstream_text) = product(opaque_types) else {
        die(
            report,
            &format!(
                "zenoh-c's opaque-type source is absent at {opaque_types}. This \
                 gate reads upstream's own declaration of the correspondence; \
                 without it there is nothing to check against."
            ),
        );
        return 1;
    };
    let abi = artifact_root::pure_join(crate_src, "abi.rs");
    let origin = artifact_root::pure_join(crate_src, "abi_origin.rs");
    let mut texts = Vec::new();
    for f in [&abi, &origin] {
        match source(f) {
            Some(text) => texts.push(text),
            None => {
                die(report, &format!("{f} is absent."));
                return 1;
            }
        }
    }
    let (abi_text, origin_text) = (&texts[0], &texts[1]);
    let rows = rust_pairs(origin_text, "WZ_CAPI_C_ABI_ORIGIN");
    let comp = rust_pairs(origin_text, "WZ_CAPI_C_ABI_COMPOSITION");
    let (Some(rows), Some(comp)) = (rows, comp) else {
        die(
            report,
            &format!("could not read the origin / composition tables out of {origin}."),
        );
        return 1;
    };
    check(
        report,
        &rows,
        &comp,
        &layout_names(abi_text),
        &upstream_origins(&upstream_text),
        &arm_tables(product, tables_dir),
    )
}

const FIX_UPSTREAM: &str = "
get_opaque_type_data!(ZBytes, z_owned_bytes_t);
get_opaque_type_data!(Encoding, z_owned_encoding_t);
get_opaque_type_data!(ReplyError, z_owned_reply_err_t);
get_opaque_type_data!(Option<Session>, z_owned_session_t);
";

const FIX_SIZES: [(&str, [(&str, i64); 4]); 4] = [
    (
        "nounstable",
        [
            ("z_owned_bytes_t", 32),
            ("z_owned_encoding_t", 40),
            ("z_owned_reply_err_t", 72),
            ("z_owned_session_t", 8),
        ],
    ),
    (
        "unstable",
        [
            ("z_owned_bytes_t", 32),
            ("z_owned_encoding_t", 40),
            ("z_owned_reply_err_t", 104),
            ("z_owned_session_t", 8),
        ],
    ),
    (
        "nounstable-shm",
        [
            ("z_owned_bytes_t", 40),
            ("z_owned_encoding_t", 48),
            ("z_owned_reply_err_t", 88),
            ("z_owned_session_t", 8),
        ],
    ),
    (
        "unstable-shm",
        [
            ("z_owned_bytes_t", 40),
            ("z_owned_encoding_t", 48),
            ("z_owned_reply_err_t", 120),
            ("z_owned_session_t", 8),
        ],
    ),
];

const FIX_ABI: &str = r#"
pub const WZ_CAPI_C_LAYOUT_NAMES_BASE: &[&str] = &[
    "z_owned_bytes_t",
    "z_owned_encoding_t",
    "z_owned_reply_err_t",
    "z_owned_session_t",
    "z_get_options_t",
];
"#;

const FIX_ORIGIN_OK: &str = r#"
pub const WZ_CAPI_C_ABI_ORIGIN: &[(&str, &str)] = &[
    ("z_owned_bytes_t", "ZBytes"),
    ("z_owned_encoding_t", "Encoding"),
    ("z_owned_reply_err_t", "ReplyError"),
    ("z_owned_session_t", "Option<Session>"),
    ("z_get_options_t", "@transparent"),
];
pub const WZ_CAPI_C_ABI_COMPOSITION: &[(&str, &str)] = &[
    ("z_owned_bytes_t", "32 + 8@shm"),
    ("z_owned_encoding_t", "40 + 8@shm"),
    ("z_owned_reply_err_t", "z_owned_bytes_t + z_owned_encoding_t + 32@unstable"),
];
"#;

/// The selftest's fixture tree, as the script writes it into a temporary directory.
fn fixture(
    origin_src: &str,
    upstream_src: &str,
    sizes: &[(&str, Vec<(&str, i64)>)],
) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert("fx/src/abi.rs".to_string(), FIX_ABI.to_string());
    files.insert("fx/src/abi_origin.rs".to_string(), origin_src.to_string());
    files.insert("fx/opaque.rs".to_string(), upstream_src.to_string());
    for (arm, table) in sizes {
        let text: String = table
            .iter()
            .map(|(n, v)| format!("type: {n}, align: 8, size: {v}\n"))
            .collect();
        files.insert(format!("fx/tables/{arm}.stderr"), text);
    }
    files
}

fn fix_sizes() -> Vec<(&'static str, Vec<(&'static str, i64)>)> {
    FIX_SIZES
        .iter()
        .map(|(arm, table)| (*arm, table.to_vec()))
        .collect()
}

fn run_fixture(report: &mut Report, files: &BTreeMap<String, String>) -> u8 {
    let read = |path: &str| files.get(path).cloned();
    run(report, &read, &read, "fx/opaque.rs", "fx/tables", "fx/src")
}

/// The damage cases over the crate's tables: label, origin source, the verdict wanted.
fn cases() -> Vec<(&'static str, String, u8)> {
    let empty_origin = Re::new(
        r"WZ_CAPI_C_ABI_ORIGIN: &\[\(&str, &str\)\] = &\[.*?\n\];",
        pyre::S,
    )
    .sub_str(
        FIX_ORIGIN_OK,
        "WZ_CAPI_C_ABI_ORIGIN: &[(&str, &str)] = &[\n];",
    );
    vec![
        ("the honest fixture passes", FIX_ORIGIN_OK.to_string(), 0),
        (
            "a composition that lost its unstable term reds",
            FIX_ORIGIN_OK.replace(" + 32@unstable", ""),
            1,
        ),
        (
            "a wrong upstream origin reds",
            FIX_ORIGIN_OK.replace("\"ReplyError\"", "\"Option<ReplyError>\""),
            1,
        ),
        (
            "dropping an origin row reds",
            FIX_ORIGIN_OK.replace("    (\"z_owned_session_t\", \"Option<Session>\"),\n", ""),
            1,
        ),
        (
            "classifying a real opaque type away reds",
            FIX_ORIGIN_OK.replace("\"ReplyError\"", "\"@transparent\""),
            1,
        ),
        (
            "dropping a composition row for a moving type reds",
            FIX_ORIGIN_OK.replace("    (\"z_owned_bytes_t\", \"32 + 8@shm\"),\n", ""),
            1,
        ),
        (
            "composing a type that does not move reds",
            FIX_ORIGIN_OK.replace(
                "    (\"z_owned_bytes_t\", \"32 + 8@shm\"),\n",
                "    (\"z_owned_bytes_t\", \"32 + 8@shm\"),\n    (\"z_owned_session_t\", \"8\"),\n",
            ),
            1,
        ),
        ("an empty origin table reds", empty_origin, 1),
    ]
}

const ONE_LINE: &str = concat!(
    "#[cfg(feature = \"liveliness-get\")]\n",
    "pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS_GET: &[&str] = &[\"z_a_t\"];\n",
    "#[cfg(not(feature = \"liveliness-get\"))]\n",
    "pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS_GET: &[&str] = &[];\n",
    "#[cfg(feature = \"query\")]\n",
    "pub const WZ_CAPI_C_LAYOUT_NAMES_QUERY: &[&str] = &[\n",
    "    \"z_b_t\", // uint8_t _0[24]; }\n",
    "];\n",
);

/// The selftest's report and its failure count.
fn selftest_report() -> (Report, usize) {
    let mut report = Report::default();
    let mut failures = 0;
    let got_names = layout_names(ONE_LINE);
    if got_names != ["z_a_t", "z_b_t"] {
        report.err(format!(
            "  selftest FAIL: a one-line layout table leaked cfg strings: {}",
            py_str_list(&got_names)
        ));
        failures += 1;
    }
    for (label, origin_src, want) in cases() {
        let got = run_fixture(
            &mut report,
            &fixture(&origin_src, FIX_UPSTREAM, &fix_sizes()),
        );
        let ok = got == want;
        failures += usize::from(!ok);
        report.out(format!(
            "  [{}] {label} (want rc={want}, got {got})",
            if ok { "ok" } else { "FAILED" }
        ));
    }

    let got = run_fixture(
        &mut report,
        &fixture(FIX_ORIGIN_OK, "// nothing\n", &fix_sizes()),
    );
    let ok = got == 1;
    failures += usize::from(!ok);
    report.out(format!(
        "  [{}] an upstream source declaring nothing \
         reds rather than passing vacuously (want rc=1, got {got})",
        if ok { "ok" } else { "FAILED" }
    ));

    let flat: Vec<(&str, Vec<(&str, i64)>)> = fix_sizes()
        .into_iter()
        .map(|(arm, table)| (arm, table.into_iter().map(|(n, _)| (n, 8)).collect()))
        .collect();
    let got = run_fixture(&mut report, &fixture(FIX_ORIGIN_OK, FIX_UPSTREAM, &flat));
    let ok = got == 1;
    failures += usize::from(!ok);
    report.out(format!(
        "  [{}] tables in which nothing moves red \
         rather than reporting an empty population as agreement \
         (want rc=1, got {got})",
        if ok { "ok" } else { "FAILED" }
    ));

    let partial: Vec<(&str, Vec<(&str, i64)>)> = fix_sizes()
        .into_iter()
        .filter(|(arm, _)| *arm != "unstable-shm")
        .collect();
    let got = run_fixture(&mut report, &fixture(FIX_ORIGIN_OK, FIX_UPSTREAM, &partial));
    let ok = got == 1;
    failures += usize::from(!ok);
    report.out(format!(
        "  [{}] three of four tables red rather than \
         deriving the population from a partial read (want rc=1, got {got})",
        if ok { "ok" } else { "FAILED" }
    ));

    report.out(format!(
        "[capi-c-abi-provenance] selftest: {failures} failure(s)"
    ));
    report.code = u8::from(failures > 0);
    (report, failures)
}

/// Where zenoh-c's source tree is linked into the tree, relative to the artifact root
/// (`scripts/install-zenoh-c.sh`'s `EXAMPLES_PARENT`).
const REF_TREE: &str = "target/zenoh-c-ref";

/// zenoh-c's opaque-type source, in the tree `named` (`WZ_ZENOH_C_REF`) names, else in
/// `REF_TREE` under the artifact root `root` (the checkout when unset): where
/// `scripts/install-zenoh-c.sh` puts it, so the gate reads the source the job provisioned. An
/// empty `named` names nothing, as the script's `${WZ_ZENOH_C_REF:-...}` reads it.
fn opaque_source(
    named: Option<&str>,
    root: Option<&str>,
    checkout: &Path,
) -> Result<String, String> {
    let reference = match named.filter(|named| !named.is_empty()) {
        Some(named) => named.to_string(),
        None => artifact_root::artifact(REF_TREE, root, checkout)?
            .to_string_lossy()
            .into_owned(),
    };
    Ok(artifact_root::pure_join(
        &reference,
        "build-resources/opaque-types/src/lib.rs",
    ))
}

/// The gate.
pub struct CapiCAbiProvenance;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CapiCAbiProvenance;

const CLI: Cli = Cli::new(&[
    Arg::value(&["--opaque-types"], "opaque_types"),
    Arg::value(&["--tables"], "tables"),
    Arg::value(&["--crate-src"], "crate_src"),
    Arg::flag(&["--selftest"], "selftest").help("drive the checks against fixtures, including the shape the old crate swallowed"),
])
.description("R2239 (no register item) — check WHY each §5.27 api-compat-c footprint is the\nnumber it is, against upstream's own declarations.\n\nThe citation is `no register item` in the sense `debt_plane_census.py` uses: the\nitem this closes — open-debt 586, completion condition 2, \"each type's size must\nbe DERIVABLE from upstream's field composition, not fitted to a literal\" — lives\nin the agent-memory register and has no store id for `gate_provenance_lint.py`\nto resolve. It is named in prose here instead.\n\n## The class\n\n`scripts/check-capi-c-opaque-arms.sh` measures every opaque footprint this crate\ndeclares against upstream's generator, on all four feature arms. It answers \"is\nthe number right\". It cannot answer \"is the number right FOR THE REASON the\ncrate states\", because the reasons were prose.\n\nThey were also wrong. `REPLY_ERR_SIZE` was `BYTES_SIZE + ENCODING_SIZE`,\njustified by a comment saying upstream's `ReplyError` is\n`{ ZBytes payload, Encoding encoding }`. zenoh 1.10.0 gave that struct a third\nfield behind `feature = \"unstable\"`, so the composition became false on two of\nthe four arms — and the comment stating it stayed exactly as it was, because\nnothing reads a comment. The size error surfaced two rounds later as a red\nhosted job.\n\n## What this checks, and how each half is derived rather than declared\n\n1. NAME SET. `WZ_CAPI_C_ABI_ORIGIN` in `abi_origin.rs` must cover exactly the\n   union of the three `WZ_CAPI_C_LAYOUT_NAMES_*` tables in `abi.rs` — the same\n   artifact the arms gate reads out of the cdylib, here read out of the source\n   so this can run without a build.\n\n2. ORIGIN. Every row claiming an upstream Rust type must agree, string for\n   string, with `get_opaque_type_data!` in zenoh-c's\n   `build-resources/opaque-types/src/lib.rs`. The `@transparent` / `@synthetic`\n   classifications are checked in the OTHER direction: a name so marked must be\n   ABSENT from the generator's declarations. An unclassified name is a failure,\n   so the two markers cannot be used to make a hard row go away.\n\n3. COMPOSITION. Every type whose footprint MOVES across the arms it exists on\n   must carry a row in `WZ_CAPI_C_ABI_COMPOSITION`, and that row must evaluate\n   to upstream's own number on every one of those arms. The population is\n   derived from upstream's four generated tables, not from the crate's list, so\n   a type that STARTS moving arrives as a missing row. That is the check that\n   would have caught `ReplyError` at the pin bump instead of two rounds later.\n\nAn empty population on any of the three is a failure, not a pass: a run that\ncompared nothing has not agreed with anything.\n");

impl CapiCAbiProvenance {
    /// A check of the tree with the script's arguments.
    fn run_tree(
        &self,
        cx: &Context,
        opaque: Option<String>,
        tables: Option<String>,
        crate_src: Option<String>,
    ) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("[capi-c-abi-provenance] FAIL \u{2014} {e}")),
        };
        let root = cx.root().to_string_lossy().into_owned();
        let tables = match tables {
            Some(tables) => tables,
            None => match artifact_root::artifact(
                "target/zenoh-c-opaque",
                artifact_root::env_value(cx.tracer()).as_deref(),
                cx.root(),
            ) {
                Ok(path) => path.to_string_lossy().into_owned(),
                Err(message) => return Report::refused(format!("ValueError: {message}")),
            },
        };
        let crate_src =
            crate_src.unwrap_or_else(|| artifact_root::pure_join(&root, "crates/wz-capi-c/src"));
        let opaque = match opaque {
            Some(opaque) => opaque,
            None => match opaque_source(
                cx.tracer().var("WZ_ZENOH_C_REF").ok().as_deref(),
                artifact_root::env_value(cx.tracer()).as_deref(),
                cx.root(),
            ) {
                Ok(path) => path,
                Err(message) => return Report::refused(format!("ValueError: {message}")),
            },
        };
        let products = cx.tracer().outside(PRODUCTS);
        let disk = |path: &str| -> Option<String> {
            products
                .is_file(path)
                .then(|| products.read(path).ok())
                .flatten()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        };
        let source = |path: &str| -> Option<String> {
            let absolute = py::normpath(&if path.starts_with('/') {
                path.to_string()
            } else {
                py::join(
                    &cx.tracer()
                        .current_dir()
                        .map(|d| d.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path,
                )
            });
            match Path::new(&absolute).strip_prefix(cx.root()) {
                Ok(rel) => corpus
                    .text(&rel.to_string_lossy())
                    .ok()
                    .flatten()
                    .map(str::to_string),
                Err(_) => disk(path),
            }
        };
        let mut report = Report::default();
        report.code = run(&mut report, &source, &disk, &opaque, &tables, &crate_src);
        report
    }
}

impl Gate for CapiCAbiProvenance {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify capi_c_abi_provenance")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// Upstream's four size tables and, through the fixture they are made from, zenoh-c's source
    /// tree: what the api-compat-c lane and step link into the tree before they run this gate.
    #[cfg(test)]
    fn fixtures(&self) -> &'static [&'static str] {
        &["zenoh-c-opaque-tables"]
    }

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
        // argparse hands each as a `pathlib.Path`, which writes itself normalised.
        let path = |dest: &str| args.value(dest).map(artifact_root::pure_path);
        self.run_tree(cx, path("opaque_types"), path("tables"), path("crate_src"))
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        self.run_tree(cx, None, None, None)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest_report().0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cases, evaluate, fix_sizes, fixture, layout_names, run_fixture, rust_pairs,
        selftest_report, FIX_ORIGIN_OK, FIX_UPSTREAM, ONE_LINE,
    };
    use crate::gate::Report;
    use std::collections::BTreeMap;

    /// The source is read where the zenoh-c fixture is installed: the tree path under the
    /// artifact root, or the checkout without one, unless `WZ_ZENOH_C_REF` names a place.
    /// Turned red by a default read from the home directory, which no job provisions.
    #[test]
    fn the_opaque_source_is_where_the_install_puts_zenoh_c() {
        use std::path::Path;
        const FILE: &str = "build-resources/opaque-types/src/lib.rs";
        let checkout = Path::new("/c");
        assert_eq!(
            super::opaque_source(None, None, checkout),
            Ok(format!("/c/target/zenoh-c-ref/{FILE}"))
        );
        assert_eq!(
            super::opaque_source(Some(""), Some("/a"), checkout),
            Ok(format!("/a/target/zenoh-c-ref/{FILE}"))
        );
        assert_eq!(
            super::opaque_source(Some("/r"), Some("/a"), checkout),
            Ok(format!("/r/{FILE}"))
        );
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "capi_c_abi_provenance");
    }

    #[test]
    fn capi_c_abi_provenance_selftest_passes_every_case() {
        let (report, failures) = selftest_report();
        assert_eq!(failures, 0, "{}{}", report.stdout, report.stderr);
        assert_eq!(report.code, 0);
    }

    #[test]
    fn capi_c_abi_provenance_reads_a_one_line_table_without_its_cfg_strings() {
        assert_eq!(layout_names(ONE_LINE), ["z_a_t", "z_b_t"]);
    }

    #[test]
    fn capi_c_abi_provenance_judges_each_damage_case() {
        for (label, origin, want) in cases() {
            let mut report = Report::default();
            let got = run_fixture(&mut report, &fixture(&origin, FIX_UPSTREAM, &fix_sizes()));
            assert_eq!(got, want, "{label}: {}", report.stderr);
        }
    }

    #[test]
    fn capi_c_abi_provenance_names_the_swallowed_composition() {
        let mut report = Report::default();
        let origin = FIX_ORIGIN_OK.replace(" + 32@unstable", "");
        run_fixture(&mut report, &fixture(&origin, FIX_UPSTREAM, &fix_sizes()));
        assert!(report.stderr.contains(
            "  COMPOSITION MISMATCH z_owned_reply_err_t on unstable: \
             z_owned_bytes_t + z_owned_encoding_t = 72, upstream says 104\n"
        ));
        assert!(report
            .stdout
            .starts_with("[capi-c-abi-provenance] name set: 5 declared footprint(s), 5 origin row(s), 0 unattributed, 0 orphan\n"));
    }

    #[test]
    fn capi_c_abi_provenance_evaluates_axis_terms_per_arm() {
        let table: BTreeMap<String, i64> = [("a".to_string(), 3)].into_iter().collect();
        assert_eq!(evaluate("a + 8@shm", "unstable-shm", &table), Some(11));
        assert_eq!(evaluate("a + 8@shm", "unstable", &table), Some(3));
        assert_eq!(evaluate("a + 4@unstable", "nounstable", &table), Some(3));
        assert_eq!(evaluate("b + 1", "unstable", &table), None);
        assert_eq!(
            rust_pairs(FIX_ORIGIN_OK, "WZ_CAPI_C_ABI_COMPOSITION")
                .unwrap()
                .len(),
            3
        );
        assert!(rust_pairs("", "WZ_CAPI_C_ABI_ORIGIN").is_none());
    }
}
