// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `witness-boundary-gate`: every codec-elision witness the footprint script names is one
//! function, in the module its path says, behind `#[inline(never)]`, so its presence in the
//! baseline binary is a property of the source and not an optimizer decision.
//!
//! The gate Layer F of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! witness_boundary_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. `--selftest` anywhere in the argv
//! runs the selftest, any other argv the check, as the script read its argv; both print what the
//! script printed, on the same streams, with the same exit codes.
//!
//! # The rule
//!
//! A codec-elision witness is a name whose existence must be guaranteed. For every entry of
//! `CODEC_ELISION_WITNESS` in `scripts/measure-codec-footprint.sh`, the named function exists in
//! the named crate's sources, its module path is real (the last module segment is the file's stem
//! or a `mod` that file declares), and it carries `#[inline(never)]`, which makes the symbol's
//! presence in the baseline a property of the source rather than of an inlining decision an
//! unrelated edit can flip. Both sides are read without building, so it runs in the push hook and
//! at the top of Layer F.
//!
//! # Differences from the script
//!
//! 1. The tree is the corpus, not the disk: a file git ignores is not read, a crate's `src` is a
//!    directory when the corpus has a file under it, and a tree the corpus cannot read is
//!    refused as `  witness-boundary-gate FAIL:` / `    - the tree cannot be read: <error>` on
//!    stderr, exit 1.
//! 2. The selftest's fixture trees are in-memory corpora, where the script writes temporary
//!    directories.

use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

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

const SCRIPT_REL: &str = "scripts/measure-codec-footprint.sh";
const MAP_NAME: &str = "CODEC_ELISION_WITNESS";
const BOUNDARY: &str = "#[inline(never)]";

/// `[codec-close]="wz_session_core::handshake_encode::encode_close"`
static ENTRY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*\[([^\]]+)\]\s*=\s*"([^"]*)"\s*$"#, pyre::NONE));
static MAP_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^\s*declare\s+-A\s+{MAP_NAME}=\(\s*$"),
        pyre::NONE,
    )
});
static MAP_CLOSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*\)\s*$", pyre::NONE));

/// The `(codec, witness path)` pairs the footprint script's array declares, comment lines
/// inside the block skipped, the block ended at its closing paren.
fn witnesses(script: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in py::splitlines(script) {
        if !inside {
            if MAP_OPEN.match_(line).is_some() {
                inside = true;
            }
            continue;
        }
        if MAP_CLOSE.match_(line).is_some() {
            break;
        }
        if py::lstrip(line).starts_with('#') {
            continue;
        }
        if let Some(found) = ENTRY.match_(line) {
            out.push((found.g(1).to_string(), found.g(2).to_string()));
        }
    }
    out
}

fn fn_def_pattern(name: &str) -> Re {
    Re::new(
        &format!(
            r#"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+"[^"]*"\s+)?fn\s+{}\s*[(<]"#,
            pyre::escape(name)
        ),
        pyre::NONE,
    )
}

/// A source file's lines, as `read_text().splitlines()` gives them.
fn lines_of(text: &str) -> Vec<String> {
    py::splitlines(&py::universal_newlines(text))
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Every `fn <name>` definition under `src_root`, as `(path, index)`, in path order.
fn find_definitions(
    corpus: &Corpus,
    src_root: &str,
    name: &str,
) -> Result<Vec<(String, usize)>, wz_corpus::Error> {
    let pattern = fn_def_pattern(name);
    let mut hits = Vec::new();
    for file in corpus.files() {
        let path = file.path();
        if !path.starts_with(&format!("{src_root}/")) || !path.ends_with(".rs") {
            continue;
        }
        for (i, line) in lines_of(file.text()?).iter().enumerate() {
            if pattern.match_(line).is_some() {
                hits.push((path.to_string(), i));
            }
        }
    }
    Ok(hits)
}

/// Whether the attribute run attached to `lines[idx]` carries `#[inline(never)]`: walked upward
/// with a bracket balance, across blank and comment lines, stopping at the first line of code.
fn has_boundary(lines: &[String], idx: usize) -> bool {
    let boundary = BOUNDARY.replace(' ', "");
    let mut buf: Vec<&str> = Vec::new();
    for line in lines[..idx].iter().rev() {
        let stripped = py::strip(line);
        if buf.is_empty() && (stripped.is_empty() || stripped.starts_with("//")) {
            continue;
        }
        buf.insert(0, line);
        let joined = buf.concat();
        let count = |c: char| joined.matches(c).count();
        if count('[') == count(']') && count('(') == count(')') {
            let head = py::strip(&joined);
            if !(head.starts_with("#[") || head.starts_with("#![")) {
                return false;
            }
            if head.replace(' ', "").contains(&boundary) {
                return true;
            }
            buf.clear();
        }
    }
    false
}

/// `Path.stem` of a `/`-separated path.
fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// Whether `rel` is module `leaf`: its stem, or a file that declares `mod <leaf>` in its body.
fn holds_module(corpus: &Corpus, rel: &str, leaf: &str) -> Result<bool, wz_corpus::Error> {
    if stem(rel) == leaf {
        return Ok(true);
    }
    let text = match corpus.file(rel) {
        Some(file) => file.text()?,
        None => "",
    };
    Ok(Re::new(
        &format!(
            r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+{}\b",
            pyre::escape(leaf)
        ),
        pyre::M,
    )
    .is_match(&lines_of(text).join("\n")))
}

/// `(problems, resolved)` for every witness the footprint script declares.
fn findings(corpus: &Corpus) -> Result<(Vec<String>, Vec<String>), wz_corpus::Error> {
    let mut problems = Vec::new();
    let mut resolved = Vec::new();
    let Some(script) = corpus.file(SCRIPT_REL) else {
        return Ok((
            vec![format!(
                "{SCRIPT_REL} is not a file, so the witness map cannot be read"
            )],
            Vec::new(),
        ));
    };
    let pairs = witnesses(&py::universal_newlines(script.text()?));
    if pairs.is_empty() {
        return Ok((
            vec![format!(
                "read 0 witness(es) from {SCRIPT_REL}::{MAP_NAME} -- either the map is empty or \
                 its shape changed and this gate is grading nothing"
            )],
            Vec::new(),
        ));
    }

    for (codec, path_str) in &pairs {
        let segments: Vec<&str> = path_str.split("::").collect();
        if segments.len() < 2 {
            problems.push(format!(
                "{codec}: witness `{path_str}` is not a `crate::..::fn` path, so neither the \
                 crate nor the function it names can be resolved"
            ));
            continue;
        }
        let (crate_snake, mods, fn_name) = (
            segments[0],
            &segments[1..segments.len() - 1],
            segments[segments.len() - 1],
        );
        let src_root = format!("crates/{}/src", crate_snake.replace('_', "-"));
        let src_prefix = format!("{src_root}/");
        if !corpus
            .files()
            .iter()
            .any(|f| f.path().starts_with(&src_prefix))
        {
            problems.push(format!(
                "{codec}: witness `{path_str}` names crate `{crate_snake}`, but {src_root} is not \
                 a directory"
            ));
            continue;
        }

        let hits = find_definitions(corpus, &src_root, fn_name)?;
        if hits.is_empty() {
            problems.push(format!(
                "{codec}: witness `{path_str}` names `fn {fn_name}`, which is not defined \
                 anywhere under {src_root}. Either it was renamed (fix CODEC_ELISION_WITNESS) or \
                 it is gone -- and the runtime gate cannot tell that from an inlined symbol."
            ));
            continue;
        }
        // The definitions in the module the path names are the witness's: the runtime gate reads
        // nm by the whole path, so a function of the same name in another module (a trait's
        // method, a seam's world call) is another symbol and is not graded here.
        let hits = match mods.last() {
            Some(leaf) => {
                let mut in_module = Vec::new();
                for (rel, idx) in &hits {
                    if holds_module(corpus, rel, leaf)? {
                        in_module.push((rel.clone(), *idx));
                    }
                }
                if in_module.is_empty() {
                    let at: Vec<&str> = hits.iter().map(|(p, _)| p.as_str()).collect();
                    problems.push(format!(
                        "{codec}: witness `{path_str}` puts `{fn_name}` in module `{leaf}`, but it \
                         is defined in {}, whose stem is not `{leaf}` and which declares no `mod \
                         {leaf}`",
                        at.join(", ")
                    ));
                    continue;
                }
                in_module
            }
            None => hits,
        };
        if hits.len() > 1 {
            let at: Vec<String> = hits.iter().map(|(p, i)| format!("{p}:{}", i + 1)).collect();
            problems.push(format!(
                "{codec}: witness `{path_str}` names `fn {fn_name}`, which is defined {} times \
                 ({}). The witness must identify ONE function; nm reports one name and this gate \
                 must not guess.",
                hits.len(),
                at.join(", ")
            ));
            continue;
        }

        let (rel, idx) = &hits[0];
        let text = match corpus.file(rel) {
            Some(file) => file.text()?,
            None => "",
        };
        let lines = lines_of(text);

        if !has_boundary(&lines, *idx) {
            problems.push(format!(
                "{codec}: witness `{path_str}` ({rel}:{}) does NOT carry `{BOUNDARY}`. Its \
                 presence in the baseline binary is then an optimizer decision, which an \
                 unrelated edit flips -- that is the R2450 red, and R311y878/R311y802 are the \
                 two precedents. Add the attribute with its reason; do not drop the witness.",
                idx + 1
            ));
            continue;
        }

        resolved.push(format!("{codec} -> {rel}:{} {BOUNDARY}", idx + 1));
    }
    Ok((problems, resolved))
}

/// The check over a tree.
fn check(corpus: &Corpus) -> Report {
    let (problems, resolved) = match findings(corpus) {
        Ok(found) => found,
        Err(e) => return unreadable(&e),
    };
    let mut report = Report::default();
    if !problems.is_empty() {
        report.err("  witness-boundary-gate FAIL:");
        for line in &problems {
            report.err(format!("    - {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  witness-boundary-gate: {} witness(es) hold a boundary",
        resolved.len()
    ));
    for line in &resolved {
        report.out(format!("    {line}"));
    }
    report
}

fn unreadable(e: &wz_corpus::Error) -> Report {
    let mut report = Report::refused("  witness-boundary-gate FAIL:");
    report.err(format!("    - the tree cannot be read: {e}"));
    report
}

// ── the selftest ────────────────────────────────────────────────────────────

/// One fixture tree: its name, the map's entries, its files and whether it must pass.
struct Case {
    name: &'static str,
    entries: &'static str,
    files: Vec<(&'static str, String)>,
    want_ok: bool,
}

const GOOD: &str = "/// doc\n#[cfg(feature = \"f\")]\n#[inline(never)]\npub fn w() -> u8 { 1 }\n";

fn cases() -> Vec<Case> {
    let case = |name, entries, files: &[(&'static str, &str)], want_ok| Case {
        name,
        entries,
        files: files.iter().map(|(p, t)| (*p, t.to_string())).collect(),
        want_ok,
    };
    let inline_module = format!("pub mod m {{\n{GOOD}}}\n");
    vec![
        // A witness with the boundary resolves.
        case(
            "boundary present",
            "  [c]=\"wz_x::m::w\"\n",
            &[("crates/wz-x/src/m.rs", GOOD)],
            true,
        ),
        // The defect itself: pinned, reachable, no boundary.
        case(
            "boundary absent",
            "  [c]=\"wz_x::m::w\"\n",
            &[("crates/wz-x/src/m.rs", "pub fn w() -> u8 { 1 }\n")],
            false,
        ),
        // A renamed function: the cause the runtime gate can only guess at.
        case(
            "renamed away",
            "  [c]=\"wz_x::m::w\"\n",
            &[(
                "crates/wz-x/src/m.rs",
                "#[inline(never)]\npub fn other() -> u8 { 1 }\n",
            )],
            false,
        ),
        // Right name, wrong module.
        case(
            "wrong module",
            "  [c]=\"wz_x::gone::w\"\n",
            &[("crates/wz-x/src/m.rs", GOOD)],
            false,
        ),
        // Ambiguous: two definitions in the module the path names cannot be graded.
        case(
            "ambiguous name",
            "  [c]=\"wz_x::m::w\"\n",
            &[
                ("crates/wz-x/src/m.rs", GOOD),
                ("crates/wz-x/src/a/m.rs", GOOD),
            ],
            false,
        ),
        // The same name in another module, a trait's method declared there, is another symbol.
        case(
            "same name in another module",
            "  [c]=\"wz_x::m::w\"\n",
            &[
                ("crates/wz-x/src/m.rs", GOOD),
                ("crates/wz-x/src/n.rs", "    fn w(&mut self) -> u8;\n"),
            ],
            true,
        ),
        // An absent crate is a FAIL, not a skip.
        case(
            "crate absent",
            "  [c]=\"wz_nope::m::w\"\n",
            &[("crates/wz-x/src/m.rs", GOOD)],
            false,
        ),
        // A map with no entries must not report green.
        case("empty map", "", &[("crates/wz-x/src/m.rs", GOOD)], false),
        // Comment lines inside the block are skipped, not parsed as entries.
        case(
            "comments skipped",
            "  # [c]=\"wz_x::m::nope\"\n  [c]=\"wz_x::m::w\"\n",
            &[("crates/wz-x/src/m.rs", GOOD)],
            true,
        ),
        // A multi-line attribute above the boundary must not break the walk.
        case(
            "multi-line attribute",
            "  [c]=\"wz_x::m::w\"\n",
            &[(
                "crates/wz-x/src/m.rs",
                "#[inline(never)]\n#[cfg(all(\n  feature = \"f\",\n))]\npub fn w() -> u8 { 1 }\n",
            )],
            true,
        ),
        // A boundary on the previous item must not be read as this one's.
        case(
            "previous item's attribute",
            "  [c]=\"wz_x::m::w\"\n",
            &[(
                "crates/wz-x/src/m.rs",
                "#[inline(never)]\npub fn earlier() -> u8 { 0 }\npub fn w() -> u8 { 1 }\n",
            )],
            false,
        ),
        // An inline `mod` in another file's body still resolves the module half.
        case(
            "inline module",
            "  [c]=\"wz_x::m::w\"\n",
            &[("crates/wz-x/src/lib.rs", inline_module.as_str())],
            true,
        ),
    ]
}

/// The tree a case builds: the footprint script with its entries, and its files.
fn corpus_of(case: &Case) -> Corpus {
    let script = format!("declare -A {MAP_NAME}=(\n{})\n", case.entries);
    let mut files: Vec<(&str, &str)> = vec![(SCRIPT_REL, script.as_str())];
    files.extend(case.files.iter().map(|(p, t)| (*p, t.as_str())));
    Corpus::in_memory(files)
}

/// What a case got wrong.
fn run_case(case: &Case) -> Vec<String> {
    let mut failures = Vec::new();
    let (problems, resolved) = match findings(&corpus_of(case)) {
        Ok(found) => found,
        Err(e) => return vec![format!("{}: the fixture cannot be read: {e}", case.name)],
    };
    let got_ok = problems.is_empty();
    if got_ok != case.want_ok {
        let py_bool = |b: bool| if b { "True" } else { "False" };
        failures.push(format!(
            "{}: ok={}, want ok={} (problems={}, resolved={})",
            case.name,
            py_bool(got_ok),
            py_bool(case.want_ok),
            py_str_list(&problems),
            py_str_list(&resolved)
        ));
    }
    if case.want_ok && resolved.is_empty() {
        failures.push(format!("{}: passed while resolving nothing", case.name));
    }
    failures
}

fn selftest() -> Report {
    let all = cases();
    let failures: Vec<String> = all.iter().flat_map(run_case).collect();
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in &failures {
            report.err(format!("  witness-boundary-gate SELFTEST FAIL: {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  witness-boundary-gate: selftest {} case(s) OK",
        all.len()
    ));
    report
}

/// The gate.
pub struct WitnessBoundaryGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WitnessBoundaryGate;

impl Gate for WitnessBoundaryGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify witness_boundary_gate")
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
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => unreadable(&e),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|arg| arg == "--selftest") {
            return selftest();
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "witness_boundary_gate");
    }

    fn holds(name: &str) {
        let all = cases();
        let case = all.iter().find(|c| c.name == name).expect("a case");
        assert_eq!(run_case(case), Vec::<String>::new());
    }

    #[test]
    fn boundary_present() {
        holds("boundary present");
    }

    #[test]
    fn boundary_absent() {
        holds("boundary absent");
    }

    #[test]
    fn renamed_away() {
        holds("renamed away");
    }

    #[test]
    fn wrong_module() {
        holds("wrong module");
    }

    #[test]
    fn ambiguous_name() {
        holds("ambiguous name");
    }

    #[test]
    fn same_name_in_another_module() {
        holds("same name in another module");
    }

    #[test]
    fn crate_absent() {
        holds("crate absent");
    }

    #[test]
    fn empty_map() {
        holds("empty map");
    }

    #[test]
    fn comments_skipped() {
        holds("comments skipped");
    }

    #[test]
    fn multi_line_attribute() {
        holds("multi-line attribute");
    }

    #[test]
    fn previous_items_attribute() {
        holds("previous item's attribute");
    }

    #[test]
    fn inline_module() {
        holds("inline module");
    }

    #[test]
    fn the_selftest_counts_its_cases() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  witness-boundary-gate: selftest 12 case(s) OK\n"
        );
    }

    #[test]
    fn the_check_prints_each_witness_or_each_problem() {
        let script = format!(
            "x=1\ndeclare -A {MAP_NAME}=(\n  # history\n  [a]=\"wz_x::m::w\"\n  [b]=\"wz_x::m::v\"\n)\n  [c]=\"wz_x::m::u\"\n"
        );
        let good = format!("{GOOD}\n#[inline(never)]\nfn v() {{}}\n");
        let corpus = Corpus::in_memory([
            (SCRIPT_REL, script.as_str()),
            ("crates/wz-x/src/m.rs", good.as_str()),
        ]);
        let report = check(&corpus);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "  witness-boundary-gate: 2 witness(es) hold a boundary\n    a -> \
             crates/wz-x/src/m.rs:4 #[inline(never)]\n    b -> crates/wz-x/src/m.rs:7 \
             #[inline(never)]\n"
        );

        let bare = Corpus::in_memory([
            (SCRIPT_REL, script.as_str()),
            (
                "crates/wz-x/src/m.rs",
                "pub fn w() {}\n#[inline(never)]\nfn v() {}\n",
            ),
            ("crates/wz-x/src/x/m.rs", "fn v() {}\n"),
            ("crates/wz-x/src/n.rs", "fn v() {}\n"),
        ]);
        let report = check(&bare);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert_eq!(
            report.stderr,
            "  witness-boundary-gate FAIL:\n    - a: witness `wz_x::m::w` (crates/wz-x/src/m.rs:1) \
             does NOT carry `#[inline(never)]`. Its presence in the baseline binary is then an \
             optimizer decision, which an unrelated edit flips -- that is the R2450 red, and \
             R311y878/R311y802 are the two precedents. Add the attribute with its reason; do not \
             drop the witness.\n    - b: witness `wz_x::m::v` names `fn v`, which is defined 2 \
             times (crates/wz-x/src/m.rs:3, crates/wz-x/src/x/m.rs:1). The witness must identify \
             ONE function; nm reports one name and this gate must not guess.\n"
        );

        let missing = check(&Corpus::in_memory(Vec::<(&str, &str)>::new()));
        assert_eq!(
            missing.stderr,
            "  witness-boundary-gate FAIL:\n    - scripts/measure-codec-footprint.sh is not a \
             file, so the witness map cannot be read\n"
        );
        let crate_only = Corpus::in_memory([(
            SCRIPT_REL,
            "declare -A CODEC_ELISION_WITNESS=(\n  [z]=\"w\"\n)\n",
        )]);
        assert!(check(&crate_only)
            .stderr
            .contains("- z: witness `w` is not a `crate::..::fn` path"));
    }

    #[test]
    fn the_walk_and_the_stem_read_as_python_does() {
        let lines = lines_of("#[inline( never )]\n\n// note\n#[doc = \"[\"]\n]\nfn w() {}\n");
        assert!(has_boundary(&lines, 5));
        assert!(!has_boundary(&lines_of("fn w() {}\n"), 0));
        assert_eq!(stem("crates/a/src/m.rs"), "m");
        assert_eq!(stem("crates/a/src/.rs"), ".rs");
        assert_eq!(stem("crates/a/src/a.b.rs"), "a.b");
    }

    #[test]
    fn a_selftest_anywhere_in_the_argv_is_the_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let argv = ["x".to_string(), "--selftest".to_string()];
        assert_eq!(WitnessBoundaryGate.main(&cx, &argv).code, 0);
        let check = WitnessBoundaryGate.main(&cx, &[]);
        assert_eq!(check.code, 1);
        assert!(check
            .stderr
            .starts_with("  witness-boundary-gate FAIL:\n    - the tree cannot be read: "));
    }
}
