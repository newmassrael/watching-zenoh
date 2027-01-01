// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `capi-c-wz-door-header`: every wz-own door of each C surface is declared in its header, and
//! every declaration there has a door, the prefix read from the header's own include guard.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! capi_c_wz_door_header`, in place of its script. The script stays for the modules that import it
//! (`capi_c_abi_pin`), until they are ported.
//!
//! The port of `scripts/lib/capi_c_wz_door_header.py`, whose docstring states why both
//! directions are errors and why both populations must be non-empty.
//!
//! Deliberate differences:
//!
//! 1. The crate's sources are the corpus's files under its `src` directory: a work tree's
//!    untracked files git does not ignore are among them, where the script's `git ls-files`
//!    lists tracked files only. A commit's corpus is the script's list exactly.
//! 2. A failing selftest prints a set of names sorted, where the script prints Python's `repr`
//!    of a `set`, whose order is the hash's.
//! 3. `surface_for`, which only other scripts call, is not ported here; it belongs to the port
//!    of the first gate that calls it.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-capi-c/include/wz_capi_c.h",
        "crates/wz-capi-c/src",
        "crates/wz-capi-dissect/include/wz_dissect.h",
        "crates/wz-capi-dissect/src",
    ],
    env: &[],
    outside: &[],
};

/// Each C surface's header; the crate is the header's grandparent.
pub const SURFACES: [&str; 2] = [
    "crates/wz-capi-c/include/wz_capi_c.h",
    "crates/wz-capi-dissect/include/wz_dissect.h",
];

static GUARD: LazyLock<Re> = LazyLock::new(|| Re::new(r"^#ifndef\s+([A-Z0-9_]+)_H\s*$", pyre::M));
static EXPORT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"#\[no_mangle\]\s*(?:#\[[^\]]*\]\s*)*pub\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+([A-Za-z0-9_]+)"#,
        pyre::NONE,
    )
});
static BLOCK_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"/\*.*?\*/", pyre::S));
static LINE_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"//[^\n]*", pyre::NONE));

/// The symbol prefix a header owns, read from its include guard; `Err` is the script's `Fatal`.
pub fn prefix_of(header_text: &str, place: &str) -> Result<String, String> {
    match GUARD.search(header_text) {
        Some(m) => Ok(format!("{}_", m.g(1).to_lowercase())),
        None => Err(format!(
            "{place} has no `#ifndef <NAME>_H` guard, so the prefix this gate compares on cannot \
             be derived. A hardcoded prefix would match nothing after a rename and report \
             agreement."
        )),
    }
}

/// The source tree whose doors a header declares: `<crate>/include/<h>.h` gives `<crate>/src`.
pub fn src_of(header: &str) -> String {
    let parts: Vec<&str> = header.split('/').collect();
    let crate_dir = &parts[..parts.len().saturating_sub(2)];
    let mut out = crate_dir.join("/");
    if !out.is_empty() {
        out.push('/');
    }
    out.push_str("src");
    out
}

/// Whether a path's suffix is `.rs` as `pathlib` reads a suffix: the last dot of the name, not
/// its first character and not its last.
fn is_rs(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => &name[at..] == ".rs",
        _ => false,
    }
}

/// Every symbol of `prefix` the sources under `src` publish with `#[no_mangle]`.
pub fn exported(corpus: &Corpus, prefix: &str, src: &str) -> wz_corpus::Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for path in corpus.under(src) {
        if !is_rs(&path) {
            continue;
        }
        let Some(text) = corpus.text(&path)? else {
            continue;
        };
        for m in EXPORT.finditer(text) {
            if m.g(1).starts_with(prefix) {
                names.insert(m.g(1).to_string());
            }
        }
    }
    Ok(names)
}

/// Every symbol of `prefix` the header declares: an identifier, `(`, and a `;` before any `{`,
/// comments removed first. `T (*` opens a pointer to a function returning `T`, which names a type
/// and no function.
pub fn declared(header_text: &str, prefix: &str) -> BTreeSet<String> {
    let stripped = BLOCK_COMMENT.sub_str(header_text, " ");
    let stripped = LINE_COMMENT.sub_str(&stripped, " ");
    let call = Re::new(
        &format!(r"\b({}[A-Za-z0-9_]*)\s*\(", pyre::escape(prefix)),
        pyre::NONE,
    );
    let mut names = BTreeSet::new();
    for m in call.finditer(&stripped) {
        let tail = &stripped[m.end()..];
        if tail.trim_start().starts_with('*') {
            continue;
        }
        if let Some(end) = tail.find(';') {
            if tail.find('{').is_none_or(|brace| end < brace) {
                names.insert(m.g(1).to_string());
            }
        }
    }
    names
}

/// One surface graded into `report`; `Ok(false)` is a finding, `Err` the script's `Fatal`.
fn run_one(corpus: &Corpus, header: &str, report: &mut Report) -> Result<bool, String> {
    let header_text = match corpus.text(header).map_err(|e| e.to_string())? {
        Some(text) => text,
        None => {
            report.err(format!(
                "capi-c-wz-door-header: FAIL -- {header} is missing. Item 631 (다) is what put it \
                 there; deleting it puts a consumer back to writing its own externs."
            ));
            return Ok(false);
        }
    };
    let prefix = prefix_of(header_text, header)?;
    let have = exported(corpus, &prefix, &src_of(header)).map_err(|e| e.to_string())?;
    let said = declared(header_text, &prefix);

    let mut findings: Vec<String> = Vec::new();
    if have.is_empty() {
        findings.push(format!(
            "no `{prefix}*` door found in the crate's tracked sources. The scanner has stopped \
             seeing `#[no_mangle] pub extern \"C\" fn`, so its agreement with the header means \
             nothing."
        ));
    }
    if said.is_empty() {
        findings.push(format!(
            "no `{prefix}*` declaration found in {header}. The header reader has stopped \
             working, on the same argument."
        ));
    }
    for name in have.difference(&said) {
        findings.push(format!(
            "{name} is EXPORTED but not declared. A consumer calling it has to write its own \
             extern, which is the copy this header removes."
        ));
    }
    for name in said.difference(&have) {
        findings.push(format!(
            "{name} is DECLARED but not exported. That links and then fails at load, or at the \
             first call under lazy binding."
        ));
    }
    if !findings.is_empty() {
        report.err("capi-c-wz-door-header: FAIL");
        for f in findings {
            report.err(format!("  {f}"));
        }
        return Ok(false);
    }
    report.out(format!(
        "capi-c-wz-door-header: OK -- {} `{prefix}*` door(s), each declared in {header} and no \
         declaration without one",
        have.len()
    ));
    Ok(true)
}

/// Every surface, in order, into one report.
pub fn run(corpus: &Corpus, surfaces: &[&str]) -> Report {
    let mut report = Report::default();
    let mut clean = true;
    for header in surfaces {
        match run_one(corpus, header, &mut report) {
            Ok(ok) => clean &= ok,
            Err(fatal) => {
                report.err(format!("capi-c-wz-door-header: FAIL -- {fatal}"));
                report.code = 1;
                return report;
            }
        }
    }
    if clean {
        report.out(format!(
            "capi-c-wz-door-header: {} C surface(s) graded, both ways",
            surfaces.len()
        ));
    } else {
        report.code = 1;
    }
    report
}

/// The selftest's header: a door declared and exported, one declared only, one named in a
/// comment only.
const SELFTEST_HEADER: &str = "
#ifndef WZ_CAPI_C_H
#define WZ_CAPI_C_H
/* wz_capi_c_in_a_comment_only(size_t) is mentioned here and not declared. */
size_t wz_capi_c_declared_and_exported(void);
size_t wz_capi_c_declared_only(void);
#endif
";

/// A set of names as the failure message prints it (difference 2).
fn set_repr(names: &BTreeSet<String>) -> String {
    if names.is_empty() {
        return "set()".to_string();
    }
    let items: Vec<String> = names.iter().map(|n| py_str(n)).collect();
    format!("{{{}}}", items.join(", "))
}

/// The selftest's first failure, as the script prints it; none when every case holds.
fn selftest_failure() -> Option<String> {
    let prefix = match prefix_of(SELFTEST_HEADER, "the header") {
        Ok(prefix) => prefix,
        Err(fatal) => return Some(format!("capi-c-wz-door-header: FAIL -- {fatal}")),
    };
    if prefix != "wz_capi_c_" {
        return Some(format!("selftest: prefix_of gave {}", py_str(&prefix)));
    }
    let said = declared(SELFTEST_HEADER, &prefix);
    let want: BTreeSet<String> = ["wz_capi_c_declared_and_exported", "wz_capi_c_declared_only"]
        .into_iter()
        .map(String::from)
        .collect();
    if said != want {
        return Some(format!("selftest: declared() gave {}", set_repr(&said)));
    }
    let body = "#ifndef WZ_X_H\nsize_t wz_x_inline(void) { return 0; }\n#endif\n";
    if !declared(body, "wz_x_").is_empty() {
        return Some("selftest: a function BODY was read as a declaration".to_string());
    }
    if prefix_of("size_t wz_capi_c_thing(void);\n", "the header").is_ok() {
        return Some("selftest: a header with no guard was accepted".to_string());
    }
    None
}

/// The gate.
pub struct CapiCWzDoorHeader;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CapiCWzDoorHeader;

impl Gate for CapiCWzDoorHeader {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/capi_c_wz_door_header.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The script takes no argument but `--selftest`.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, &SURFACES),
            Err(e) => Report::refused(format!("capi-c-wz-door-header: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        match selftest_failure() {
            Some(message) => Report::refused(message),
            None => {
                let mut report = Report::default();
                report.out("capi-c-wz-door-header: selftest OK");
                report
            }
        }
    }

    /// `--selftest` anywhere in argv runs the selftest; anything else, the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        declared, exported, is_rs, prefix_of, run, selftest_failure, src_of, SELFTEST_HEADER,
    };
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "capi_c_wz_door_header");
    }

    const HEADER: &str = "crates/wz-capi-c/include/wz_capi_c.h";

    fn surface(header: &str, lib: &str) -> Corpus {
        Corpus::in_memory(vec![
            (HEADER.to_string(), header.to_string()),
            ("crates/wz-capi-c/src/lib.rs".to_string(), lib.to_string()),
        ])
    }

    #[test]
    fn capi_c_wz_door_header_selftest_holds() {
        assert_eq!(selftest_failure(), None);
    }

    #[test]
    fn capi_c_wz_door_header_reads_the_prefix_from_the_guard() {
        assert_eq!(prefix_of(SELFTEST_HEADER, "h").unwrap(), "wz_capi_c_");
        let fatal = prefix_of("size_t wz_capi_c_thing(void);\n", "x.h").unwrap_err();
        assert!(fatal.starts_with("x.h has no `#ifndef <NAME>_H` guard"));
    }

    #[test]
    fn capi_c_wz_door_header_counts_declarations_and_not_comments_or_bodies() {
        let said: Vec<String> = declared(SELFTEST_HEADER, "wz_capi_c_")
            .into_iter()
            .collect();
        assert_eq!(
            said,
            ["wz_capi_c_declared_and_exported", "wz_capi_c_declared_only"]
        );
        assert!(declared(
            "#ifndef WZ_X_H\nsize_t wz_x_inline(void) { return 0; }\n#endif\n",
            "wz_x_"
        )
        .is_empty());
        assert!(
            declared("// wz_x_a(void);\nint wz_x_b(void); // wz_x_c(\n", "wz_x_")
                .into_iter()
                .eq(["wz_x_b".to_string()])
        );
        assert!(
            declared(
                "typedef wz_x_t (*wz_x_fn)(int);\nwz_x_t wz_x_a( void );\n",
                "wz_x_"
            )
            .into_iter()
            .eq(["wz_x_a".to_string()]),
            "a type a callback returns is no function"
        );
    }

    #[test]
    fn capi_c_wz_door_header_passes_both_ways() {
        let corpus = surface(
            "#ifndef WZ_CAPI_C_H\nint wz_capi_c_a(void);\n#endif\n",
            "#[no_mangle]\n#[allow(x)]\npub unsafe extern \"C\" fn wz_capi_c_a() {}\npub extern \"C\" fn wz_capi_c_mangled() {}\n#[no_mangle]\npub extern \"C\" fn z_open() {}\n",
        );
        let report = run(&corpus, &[HEADER]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "capi-c-wz-door-header: OK -- 1 `wz_capi_c_*` door(s), each declared in crates/wz-capi-c/include/wz_capi_c.h and no declaration without one\ncapi-c-wz-door-header: 1 C surface(s) graded, both ways\n"
        );
    }

    #[test]
    fn capi_c_wz_door_header_refuses_each_direction() {
        let corpus = surface(
            "#ifndef WZ_CAPI_C_H\nint wz_capi_c_declared(void);\n#endif\n",
            "#[no_mangle]\npub extern \"C\" fn wz_capi_c_exported() {}\n",
        );
        let report = run(&corpus, &[HEADER]);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        assert_eq!(
            report.stderr,
            "capi-c-wz-door-header: FAIL\n  wz_capi_c_exported is EXPORTED but not declared. A consumer calling it has to write its own extern, which is the copy this header removes.\n  wz_capi_c_declared is DECLARED but not exported. That links and then fails at load, or at the first call under lazy binding.\n"
        );
    }

    #[test]
    fn capi_c_wz_door_header_refuses_an_empty_population_a_missing_header_and_no_guard() {
        let report = run(&surface("#ifndef WZ_CAPI_C_H\n#endif\n", ""), &[HEADER]);
        assert!(report
            .stderr
            .contains("  no `wz_capi_c_*` door found in the crate's tracked sources."));
        assert!(report.stderr.contains(
            "  no `wz_capi_c_*` declaration found in crates/wz-capi-c/include/wz_capi_c.h."
        ));
        let report = run(&Corpus::in_memory(vec![("crates/a.rs", "")]), &[HEADER]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "capi-c-wz-door-header: FAIL -- crates/wz-capi-c/include/wz_capi_c.h is missing."
        ));
        let report = run(&surface("int wz_capi_c_a(void);\n", ""), &[HEADER]);
        assert_eq!(
            report.stderr,
            "capi-c-wz-door-header: FAIL -- crates/wz-capi-c/include/wz_capi_c.h has no `#ifndef <NAME>_H` guard, so the prefix this gate compares on cannot be derived. A hardcoded prefix would match nothing after a rename and report agreement.\n"
        );
    }

    #[test]
    fn capi_c_wz_door_header_reads_rust_under_the_crates_src() {
        assert_eq!(src_of(HEADER), "crates/wz-capi-c/src");
        assert!(is_rs("a/b.rs") && is_rs("a/x.y.rs"));
        assert!(!is_rs("a/.rs") && !is_rs("a/b.rsx") && !is_rs("a/b."));
        let corpus = Corpus::in_memory(vec![
            (
                "crates/c/src/a.rs",
                "#[no_mangle] pub extern \"C\" fn wz_c_a() {}",
            ),
            (
                "crates/c/src/b.txt",
                "#[no_mangle] pub extern \"C\" fn wz_c_b() {}",
            ),
            (
                "crates/c/srcx/c.rs",
                "#[no_mangle] pub extern \"C\" fn wz_c_c() {}",
            ),
        ]);
        let have: Vec<String> = exported(&corpus, "wz_c_", "crates/c/src")
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(have, ["wz_c_a"]);
    }
}
