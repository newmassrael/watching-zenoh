// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `dissect-label-census`: every value a dissect `FieldValue::Label` carries is decided, and
//! the decided vocabularies are held to the vendored zenoh-pico's numbered enum members.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh dissect_label_census`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's. It reads no argument, as the script read none: it runs
//! its census whatever its argv says, `--selftest` included.
//!
//! # The rule
//!
//! Every value a dissect `FieldValue::Label` carries is decided: every `label(..)` site's value
//! expression is decided here (by a function, by a method or by zenoh-pico's numbered enum
//! members), every literal a decided walker can emit is a pico member or is declared with a reason,
//! and no declared exception is stale. Placement (which carriers emit a label) is `dissect.rs`'s
//! own tests' business.
//!
//! # Differences from the script
//!
//! 1. The pico header is read from the corpus of the `vendor/zenoh-pico` submodule, the blobs of
//!    the submodule's own HEAD (`Corpus::submodule`), where the script reads the file in the
//!    checkout's working tree. A submodule that is not checked out, or a file that is absent, is
//!    refused with the `FileNotFoundError` text on stderr, exit 1, where the script dies with a
//!    traceback.
//! 2. A method of `DECIDED_BY_METHOD` whose header has no `{` after it reads as absent (the
//!    table is stale), where the script's `str.index` raises.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-codecs/src/whatami.rs",
        "crates/wz-session-core/src/dissect.rs",
        "crates/wz-session-core/src/qos.rs",
        "crates/wz-session-core/src/query_mode.rs",
        "vendor/zenoh-pico",
    ],
    env: &[],
    outside: &[
        "the checkout of vendor/zenoh-pico",
        "the location of the tree",
    ],
};

const DISSECT: &str = "crates/wz-session-core/src/dissect.rs";
const QOS: &str = "crates/wz-session-core/src/qos.rs";
const WHATAMI: &str = "crates/wz-codecs/src/whatami.rs";
const QUERY_MODE: &str = "crates/wz-session-core/src/query_mode.rs";
const PICO: &str = "vendor/zenoh-pico";

/// The pico header that spells both value sets, inside the submodule.
fn pico_constants() -> String {
    ["include", "zenoh-pico", "api", "constants.h"].join("/")
}

/// Label value expressions decided by a function, keyed as written at the `label(` call, with
/// what pins each.
const DECIDED_BY_FUNCTION: [(&str, &str); 3] = [
    (
        "name",
        "crate::ext_name::ext_name(), decided by wz-verify dissect_name_census",
    ),
    (
        "sn_res_word(sn_res)",
        "crate::dissect::sn_res_word, upstream's Bits::S8..S64 vocabulary, adjudicated by \
         wz-verify sn_resolution_words (Layer C0): the mapping is pinned to the router \
         version and checked against this function and against the zenohd interop lane's \
         constants",
    ),
    (
        "sn_res_word(sn_res >> 2)",
        "the same sn_res_word at the request-ID shift, same adjudicator",
    ),
];

/// A walker whose label value is a literal chosen inside it, with the pico enum whose members
/// must spell those literals.
struct PicoSpec {
    field: &'static str,
    walker: &'static str,
    prefix: &'static str,
    /// values the wire carries that pico does not name, each with why
    extra: &'static [(&'static str, &'static str)],
}

/// In the order `sorted(DECIDED_BY_PICO.items())` walks them.
const DECIDED_BY_PICO: [PicoSpec; 2] = [
    PicoSpec {
        field: "congestion",
        walker: "read_qos_z64",
        prefix: "Z_CONGESTION_CONTROL_",
        extra: &[(
            "BlockFirst",
            "upstream's third congestion state (QoSType::F_FLAG alone); pico has two, and the \
             divergence is pinned by \
             a_qos_byte_that_blocks_only_the_first_is_read_as_neither_drop_nor_block",
        )],
    },
    PicoSpec {
        field: "target",
        walker: "read_target_z64",
        prefix: "Z_QUERY_TARGET_",
        extra: &[],
    },
];

/// A label value a walker does not spell: the site calls a method, and the vocabulary is that
/// method's arms, checked against pico in both directions.
struct MethodSpec {
    field: &'static str,
    source: &'static str,
    type_name: &'static str,
    method: &'static str,
    prefix: &'static str,
    /// the method spells its words in lowercase
    lower: bool,
    sites: &'static [&'static str],
    extra: &'static [(&'static str, &'static str)],
}

/// In the order `sorted(DECIDED_BY_METHOD.items())` walks them.
const DECIDED_BY_METHOD: [MethodSpec; 3] = [
    MethodSpec {
        field: "consolidation_name",
        source: QUERY_MODE,
        type_name: "ConsolidationMode",
        method: "wire_word",
        prefix: "Z_CONSOLIDATION_MODE_",
        lower: false,
        sites: &["consolidation_word"],
        extra: &[(
            "Auto",
            "pico's AUTO is the sentinel -1, which its encoder never writes, so it is not a \
             numbered member; zenoh numbers it 0 and its decoder reads 0 as Auto",
        )],
    },
    MethodSpec {
        field: "priority",
        source: QOS,
        type_name: "Priority",
        method: "name",
        prefix: "Z_PRIORITY_",
        lower: false,
        sites: &[
            "priority.name()",
            "crate::qos::Priority::from_wire(priority as u8).name()",
        ],
        extra: &[],
    },
    MethodSpec {
        field: "whatami_name",
        source: WHATAMI,
        type_name: "WhatAmI",
        method: "to_str",
        prefix: "Z_WHATAMI_",
        lower: true,
        sites: &["r.to_str()"],
        extra: &[],
    },
];

static LABEL_CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\blabel\(", pyre::NONE));
static CAMEL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([A-Z][A-Za-z0-9]*)""#, pyre::NONE));
static LOWER: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([a-z][a-z0-9_]*)""#, pyre::NONE));
static IDENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"[a-z_][a-z0-9_]*", pyre::NONE));
static LET: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blet\s+(?:mut\s+)?([a-z_][a-z0-9_]*)", pyre::NONE));

/// The value expression of every `label(` call, as written: a depth-aware split, so a value
/// with parentheses of its own is read whole.
pub fn label_sites(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in LABEL_CALL.finditer(src) {
        if m.start() >= 3 && &src.as_bytes()[m.start() - 3..m.start()] == b"fn " {
            continue;
        }
        let mut depth = 1;
        let mut args: Vec<String> = Vec::new();
        let mut cur = String::new();
        for c in src[m.end()..].chars() {
            if c == '(' || c == '[' {
                depth += 1;
            } else if c == ')' || c == ']' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            if c == ',' && depth == 1 {
                args.push(py::strip(&cur).to_string());
                cur.clear();
            } else {
                cur.push(c);
            }
        }
        args.push(py::strip(&cur).to_string());
        if let Some(value) = args.get(2) {
            out.push(value.clone());
        }
    }
    out
}

/// The body of the free function `fn name(`: to the first lone `}` in column 0.
fn free_fn_body<'s>(src: &'s str, name: &str) -> Option<&'s str> {
    let m = Re::new(&format!(r"\nfn {}\(", pyre::escape(name)), pyre::NONE).search(src)?;
    let end = src[m.end()..]
        .find("\n}\n")
        .map_or(src.len(), |at| m.end() + at);
    Some(&src[m.end()..end])
}

/// Every CamelCase string literal inside `fn name(..)`; none when the function is absent.
pub fn function_literals(src: &str, name: &str) -> Option<BTreeSet<String>> {
    free_fn_body(src, name).map(|body| CAMEL.findall(body).into_iter().collect())
}

/// The `let` names a walker binds, so a site can name one of them.
pub fn bound_names(src: &str, walker: &str) -> BTreeSet<String> {
    free_fn_body(src, walker)
        .map(|body| LET.findall(body).into_iter().collect())
        .unwrap_or_default()
}

/// Every CamelCase (or, `lower`, lowercase) string literal inside
/// `impl <type_name> { fn <method> }`, scoped by brace matching to the method; none when the
/// impl block or the method is absent.
pub fn impl_method_literals(
    src: &str,
    type_name: &str,
    method: &str,
    lower: bool,
) -> Option<BTreeSet<String>> {
    let block = Re::new(
        &format!(r"\bimpl\s+{}\s*\{{", pyre::escape(type_name)),
        pyre::NONE,
    )
    .search(src)?;
    let start = Re::new(
        &format!(r"\bfn\s+{}\s*\(", pyre::escape(method)),
        pyre::NONE,
    )
    .search(&src[block.end()..])?;
    let from = block.end() + start.end();
    let i = from + src[from..].find('{')?;
    let mut depth = 0;
    for (j, b) in src.bytes().enumerate().skip(i) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                let literal: &Re = if lower { &LOWER } else { &CAMEL };
                return Some(literal.findall(&src[i..=j]).into_iter().collect());
            }
        }
    }
    None
}

/// `str.capitalize` of an ASCII word.
fn capitalize(part: &str) -> String {
    let mut chars = part.chars();
    match chars.next() {
        Some(first) => first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

/// The CamelCase spelling of every numbered member of one pico enum (an alias, assigned another
/// member, is left out).
pub fn pico_members(header: &str, prefix: &str) -> BTreeSet<String> {
    let member = Re::new(
        &format!(
            r"^\s*_?{}([A-Z0-9_]+)\s*=\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*,?\s*$",
            pyre::escape(prefix)
        ),
        pyre::M,
    );
    member
        .finditer(header)
        .iter()
        .map(|m| m.g(1).split('_').map(capitalize).collect())
        .collect()
}

fn extras(extra: &[(&str, &str)]) -> BTreeSet<String> {
    extra.iter().map(|(k, _)| k.to_string()).collect()
}

/// The census's summary line, or its failures.
pub type Verdict = Result<String, Vec<String>>;

/// The census over the dissect source, the pico header and the method sources `source` reads:
/// its failures, or the summary line. An error is what the script dies on.
pub fn census(
    src: &str,
    header: &str,
    source: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Verdict, String> {
    let mut failures = Vec::new();

    // Invariant 1: every label site's value expression is decided.
    let mut decided: BTreeSet<&str> = DECIDED_BY_FUNCTION.iter().map(|(k, _)| *k).collect();
    for spec in &DECIDED_BY_METHOD {
        decided.extend(spec.sites.iter().copied());
    }
    let sites = label_sites(src);
    if sites.is_empty() {
        failures.push("no `label(` site found at all -- this census read nothing".to_string());
    }
    let unique: BTreeSet<&String> = sites.iter().collect();
    for expr in &unique {
        if decided.contains(expr.as_str()) {
            continue;
        }
        if IDENT.fullmatch(expr).is_some()
            && DECIDED_BY_PICO.iter().any(|spec| {
                function_literals(src, spec.walker)
                    .unwrap_or_default()
                    .contains(*expr)
                    || bound_names(src, spec.walker).contains(*expr)
            })
        {
            continue;
        }
        failures.push(format!(
            "the label value `{expr}` is decided nowhere -- add it to DECIDED_BY_FUNCTION with \
             what pins it, or bind it in a walker listed in DECIDED_BY_PICO"
        ));
    }

    // Invariants 2 and 3: the literal sets, against pico.
    let mut checked = 0;
    for spec in &DECIDED_BY_PICO {
        let Some(lits) = function_literals(src, spec.walker) else {
            failures.push(format!(
                "DECIDED_BY_PICO names walker `{}` for `{}`, and this file has no such function \
                 -- the table is stale",
                spec.walker, spec.field
            ));
            continue;
        };
        let allowed = pico_members(header, spec.prefix);
        if allowed.is_empty() {
            failures.push(format!(
                "pico's `{}*` enum yielded NO numbered member, so the check on `{}` would be \
                 green over an empty set",
                spec.prefix, spec.field
            ));
            continue;
        }
        let extra = extras(spec.extra);
        for value in lits
            .iter()
            .filter(|v| !allowed.contains(*v) && !extra.contains(*v))
        {
            failures.push(format!(
                "`{}` can emit {}, which pico's {}* does not spell and which is not declared in \
                 `extra` with a reason",
                spec.field,
                py_str(value),
                spec.prefix
            ));
        }
        for value in extra.intersection(&allowed) {
            failures.push(format!(
                "`{}`'s {} is declared as having no pico counterpart, but pico now spells it -- \
                 delete the `extra` entry",
                spec.field,
                py_str(value)
            ));
        }
        checked += lits.len();
    }

    // Invariants 2 and 3 again, for the vocabularies in a method's arms, both directions.
    for spec in &DECIDED_BY_METHOD {
        let text = source(spec.source)?;
        let Some(arms) = impl_method_literals(&text, spec.type_name, spec.method, spec.lower)
        else {
            failures.push(format!(
                "DECIDED_BY_METHOD names `{}::{}` for `{}`, and {} has no such method -- the \
                 table is stale",
                spec.type_name,
                spec.method,
                spec.field,
                py::basename(spec.source)
            ));
            continue;
        };
        let mut allowed = pico_members(header, spec.prefix);
        if spec.lower {
            allowed = allowed.iter().map(|m| m.to_lowercase()).collect();
        }
        if allowed.is_empty() {
            failures.push(format!(
                "pico's `{}*` enum yielded NO numbered member, so the check on `{}` would be \
                 green over an empty set",
                spec.prefix, spec.field
            ));
            continue;
        }
        let extra = extras(spec.extra);
        for value in arms
            .iter()
            .filter(|v| !allowed.contains(*v) && !extra.contains(*v))
        {
            failures.push(format!(
                "`{}::{}` can emit {}, which pico's {}* does not spell and which is not declared \
                 in `extra` with a reason",
                spec.type_name,
                spec.method,
                py_str(value),
                spec.prefix
            ));
        }
        for value in allowed
            .iter()
            .filter(|v| !arms.contains(*v) && !extra.contains(*v))
        {
            failures.push(format!(
                "pico spells {} in {}* and `{}::{}` names no such band -- a reader of that wire \
                 byte would be told a word this tree chose",
                py_str(value),
                spec.prefix,
                spec.type_name,
                spec.method
            ));
        }
        for value in extra.intersection(&allowed) {
            failures.push(format!(
                "`{}`'s {} is declared as having no pico counterpart, but pico now spells it -- \
                 delete the `extra` entry",
                spec.field,
                py_str(value)
            ));
        }
        checked += arms.len();
    }

    if !failures.is_empty() {
        return Ok(Err(failures));
    }
    let declared: usize = DECIDED_BY_PICO.iter().map(|s| s.extra.len()).sum::<usize>()
        + DECIDED_BY_METHOD
            .iter()
            .map(|s| s.extra.len())
            .sum::<usize>();
    Ok(Ok(format!(
        "dissect-label-census: {} label site(s), {} value set(s) adjudicated against vendored \
         zenoh-pico ({} of them bidirectionally), {checked} literal(s) checked, {declared} \
         declared without a pico counterpart",
        unique.len(),
        DECIDED_BY_PICO.len() + DECIDED_BY_METHOD.len(),
        DECIDED_BY_METHOD.len()
    )))
}

/// The `FileNotFoundError` text of a file the script reads and the tree lacks.
fn missing(root: &str, path: &str) -> String {
    format!(
        "FileNotFoundError: [Errno 2] No such file or directory: {}",
        py_str(&format!("{root}/{path}"))
    )
}

fn read(corpus: &Corpus, root: &str, path: &str) -> Result<String, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(text.to_string()),
        Ok(None) => Err(missing(root, path)),
        Err(e) => Err(e.to_string()),
    }
}

/// The census over the tree.
pub fn run(corpus: &Corpus, root: &str) -> Report {
    let header_path = pico_constants();
    let read_all = || -> Result<Verdict, String> {
        let src = read(corpus, root, DISSECT)?;
        let pico = corpus
            .submodule(PICO)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| missing(root, &format!("{PICO}/{header_path}")))?;
        let header = read(&pico, &format!("{root}/{PICO}"), &header_path)?;
        census(&src, &header, &|path: &str| read(corpus, root, path))
    };
    let mut report = Report::default();
    match read_all() {
        Ok(Ok(summary)) => report.out(summary),
        Ok(Err(failures)) => {
            report.err("dissect-label-census FAIL:");
            for f in failures {
                report.err(format!("  {f}"));
            }
            report.code = 1;
        }
        Err(e) => return Report::refused(e),
    }
    report
}

/// The gate.
pub struct DissectLabelCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DissectLabelCensus;

impl Gate for DissectLabelCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify dissect_label_census")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The script takes no argument.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, &cx.root().to_string_lossy()),
            Err(e) => Report::refused(e.to_string()),
        }
    }

    /// The script has no selftest: `--selftest`, like any argv, runs the census.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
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
        assert_eq!(super::GATE.name(), "dissect_label_census");
    }

    const SRC: &str = concat!(
        "fn label(name: &'static str, span: Span, value: &'static str) {}\n",
        "\nfn read_qos_z64(b: u8) {\n",
        "    let congestion = if b == 0 { \"Drop\" } else { \"Block\" };\n",
        "    label(\"congestion\", span, congestion);\n",
        "    label(\"priority\", span, priority.name());\n",
        "}\n",
        "\nfn read_target_z64(b: u8) {\n",
        "    let target = if b == 0 { \"BestMatching\" } else { \"All\" };\n",
        "    label(\"target\", span, target);\n",
        "}\n",
        "\nfn other() {\n",
        "    label(\"sn\", span, sn_res_word(sn_res >> 2));\n",
        "    label(\"r\", span, r.to_str());\n",
        "    label(\"c\", span, consolidation_word);\n",
        "}\n",
    );

    const HEADER: &str = concat!(
        "typedef enum {\n",
        "    Z_CONGESTION_CONTROL_BLOCK = 0,\n",
        "    Z_CONGESTION_CONTROL_DROP = 1,\n",
        "    Z_CONGESTION_CONTROL_DEFAULT = Z_CONGESTION_CONTROL_DROP,\n",
        "} z_congestion_control_t;\n",
        "    Z_QUERY_TARGET_BEST_MATCHING = 0,\n",
        "    Z_QUERY_TARGET_ALL = 1,\n",
        "    Z_QUERY_TARGET_ALL_COMPLETE = 2,\n",
        "    _Z_PRIORITY_CONTROL = 0,\n",
        "    Z_PRIORITY_DATA = 5,\n",
        "    Z_WHATAMI_ROUTER = 0x01,\n",
        "    Z_WHATAMI_PEER = 0x02,\n",
        "    Z_CONSOLIDATION_MODE_NONE = 0,\n",
        "    Z_CONSOLIDATION_MODE_LATEST = 2,\n",
    );

    fn sources(path: &str) -> Result<String, String> {
        Ok(match path {
            QOS => concat!(
                "impl Priority {\n    pub const fn name(self) -> &'static str {\n",
                "        match self { C => \"Control\", D => \"Data\" }\n    }\n",
                "    fn other(self) -> &'static str { \"Stray\" }\n}\n",
            ),
            WHATAMI => concat!(
                "impl WhatAmI {\n    pub fn to_str(self) -> &'static str {\n",
                "        match self { R => \"router\", P => \"peer\" }\n    }\n}\n",
            ),
            QUERY_MODE => concat!(
                "impl ConsolidationMode {\n    fn wire_word(self) -> &'static str {\n",
                "        match self { A => \"Auto\", N => \"None\", L => \"Latest\" }\n    }\n}\n",
            ),
            _ => return Err(format!("no {path}")),
        }
        .to_string())
    }

    #[test]
    fn dissect_label_census_passes_a_decided_tree() {
        let got = census(SRC, HEADER, &sources).expect("the fixture reads");
        assert_eq!(
            got,
            Ok(
                "dissect-label-census: 6 label site(s), 5 value set(s) adjudicated against \
                vendored zenoh-pico (3 of them bidirectionally), 11 literal(s) checked, 2 \
                declared without a pico counterpart"
                    .to_string()
            )
        );
    }

    #[test]
    fn dissect_label_census_refuses_an_undecided_site_and_an_unspelled_value() {
        let src = SRC
            .replace("\"All\" };", "\"Every\" };")
            .replace("r.to_str()", "whoami()");
        let got = census(&src, HEADER, &sources).expect("the fixture reads");
        assert_eq!(
            got,
            Err(vec![
                "the label value `whoami()` is decided nowhere -- add it to DECIDED_BY_FUNCTION \
                 with what pins it, or bind it in a walker listed in DECIDED_BY_PICO"
                    .to_string(),
                "`target` can emit 'Every', which pico's Z_QUERY_TARGET_* does not spell and \
                 which is not declared in `extra` with a reason"
                    .to_string(),
            ])
        );
    }

    #[test]
    fn dissect_label_census_holds_a_method_both_ways_and_an_extra_to_staleness() {
        let header = HEADER
            .replace("Z_PRIORITY_DATA = 5", "Z_PRIORITY_REAL_TIME = 5")
            .replace("MODE_NONE = 0", "MODE_AUTO = 0");
        let got = census(SRC, &header, &sources).expect("the fixture reads");
        assert_eq!(
            got,
            Err(vec![
                "`ConsolidationMode::wire_word` can emit 'None', which pico's \
                 Z_CONSOLIDATION_MODE_* does not spell and which is not declared in `extra` \
                 with a reason"
                    .to_string(),
                "`consolidation_name`'s 'Auto' is declared as having no pico counterpart, but \
                 pico now spells it -- delete the `extra` entry"
                    .to_string(),
                "`Priority::name` can emit 'Data', which pico's Z_PRIORITY_* does not spell and \
                 which is not declared in `extra` with a reason"
                    .to_string(),
                "pico spells 'RealTime' in Z_PRIORITY_* and `Priority::name` names no such band \
                 -- a reader of that wire byte would be told a word this tree chose"
                    .to_string(),
            ])
        );
    }

    #[test]
    fn dissect_label_census_names_a_stale_walker_and_an_empty_enum() {
        let src = SRC.replace("fn read_target_z64(", "fn read_target_v2(");
        let header = HEADER.replace("Z_WHATAMI_", "Z_ROLE_");
        let got = census(&src, &header, &sources).expect("the fixture reads");
        let failures = got.expect_err("a stale table fails");
        assert!(failures.contains(
            &"DECIDED_BY_PICO names walker `read_target_z64` for `target`, and this file has \
              no such function -- the table is stale"
                .to_string()
        ));
        assert!(failures.contains(
            &"pico's `Z_WHATAMI_*` enum yielded NO numbered member, so the check on \
              `whatami_name` would be green over an empty set"
                .to_string()
        ));
        assert_eq!(
            census(SRC, HEADER, &|p: &str| Err(format!("no {p}"))),
            Err(format!("no {QUERY_MODE}"))
        );
    }

    #[test]
    fn dissect_label_census_reads_sites_members_and_method_scope() {
        assert_eq!(
            label_sites("label(a, b, f(x, y)[0]); fn label(n, s, v: T) {}\nlabel(a, b)"),
            ["f(x, y)[0]"]
        );
        let members = pico_members(
            "  Z_X_ONE_TWO = 0x1,\n  _Z_X_HIDDEN = 3\n  Z_X_ALIAS = Z_X_ONE_TWO,\n",
            "Z_X_",
        );
        let members: Vec<&str> = members.iter().map(String::as_str).collect();
        assert_eq!(members, ["Hidden", "OneTwo"]);
        let scoped =
            impl_method_literals(&sources(QOS).expect("a fixture"), "Priority", "name", false);
        let scoped: Option<Vec<String>> = scoped.map(|s| s.into_iter().collect());
        assert_eq!(
            scoped,
            Some(vec!["Control".to_string(), "Data".to_string()])
        );
        assert_eq!(
            impl_method_literals("impl Priority {}", "Priority", "name", false),
            None
        );
    }
}
