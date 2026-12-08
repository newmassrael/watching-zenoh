// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `capi-replay-vocabulary`: the replay ABI names what `wz-replay` says.
//!
//! The gate Layer C1cj of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! capi_replay_vocabulary`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The replay ABI names what `wz-replay` says. The compiler holds Rust to the ABI; nothing but this
//! holds the ABI to its header. Every variant of every `pub enum` in `wz-replay`'s plan half
//! (`src/lib.rs` and every `pub mod` it declares without the `live` feature) must be `#define`d in
//! `wz_replay.h` under the prefix its `WZ-ABI-MIRRORS: <Enum> -> <PREFIX>` line names, with no
//! exemption. The `pub const WZ_REPLAY_*` of `wz-capi-replay` and the header's `#define
//! WZ_REPLAY_*` must be equal sets, except that a constant a function of the header answers (its
//! lowercased name is an exported function) is not defined under its own name and must have its
//! `_REVISION` macro twin, the one define allowed without a constant. Every shape read is refused
//! by name when it does not match, and an empty population is a failure.
//!
//! The script reads no argument and has no `--selftest`: whatever its argv, it runs the check.
//! So this gate's `main` runs the check for any argv, and its `selftest` is the check too; the
//! rules are driven over fixtures by the cargo tests below.
//!
//! # Differences from the script
//!
//! 1. A source the script reads that is missing or not UTF-8 ends it with a traceback; here it
//!    ends with `capi-replay-vocabulary: FAIL -- <path>: <why>` on stdout, exit 1. A module
//!    `lib.rs` declares, or a re-exported module, that is missing is skipped by both.
//! 2. A `pub use` with an empty brace group ends the script with a traceback; here it names
//!    nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-capi-replay/include/wz_replay.h",
        "crates/wz-capi-replay/src/lib.rs",
        "crates/wz-replay/src",
        "crates/wz-workload/src",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const UPSTREAM: &str = "crates/wz-replay/src";
const ABI: &str = "crates/wz-capi-replay/src/lib.rs";
const HEADER: &str = "crates/wz-capi-replay/include/wz_replay.h";
const ABI_NAME: &str = "lib.rs";
const HEADER_NAME: &str = "wz_replay.h";

static MOD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*pub mod\s+([a-z_][a-z0-9_]*)\s*;", pyre::M));
static LIVE_GATE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"#\s*\[\s*cfg\s*\(\s*feature\s*=\s*"live"\s*\)\s*\]"#,
        pyre::NONE,
    )
});
static PUB_ENUM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub enum\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{", pyre::M));
static VARIANT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}([A-Z][A-Za-z0-9_]*)\s*(?:\{|\(|,|$)", pyre::M));
static MIRRORS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"WZ-ABI-MIRRORS:\s*([A-Za-z_][A-Za-z0-9_]*)\s*->\s*(WZ_REPLAY_[A-Z0-9_]*)",
        pyre::NONE,
    )
});
static PUB_CONST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub const\s+(WZ_REPLAY_[A-Z0-9_]+)\s*:", pyre::M));
static DEFINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^#define\s+(WZ_REPLAY_[A-Z0-9_]+)\b", pyre::M));
static INCLUDE_GUARD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^#\s*ifndef\s+(WZ_REPLAY_[A-Z0-9_]+)\s*\n#\s*define\s+\1\b",
        pyre::M,
    )
});
static FUNCTION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[A-Za-z_][A-Za-z0-9_ *]*\b(wz_replay_[a-z0-9_]+)\s*\(",
        pyre::M,
    )
});
static REEXPORT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^pub use\s+(wz_[a-z0-9_]+)::([a-z_][a-z0-9_]*)::(?:\{([^}]*)\}|([A-Za-z_][A-Za-z0-9_]*))\s*;",
        pyre::M,
    )
});

/// `FlipBit` -> `FLIP_BIT`: an underscore before every capital but the first, upper-cased.
fn screaming(variant: &str) -> String {
    let mut out = String::new();
    for (i, c) in variant.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push('_');
        }
        out.extend(c.to_uppercase());
    }
    out
}

/// The text of a file the script reads whole.
fn required<'c>(corpus: &'c Corpus, path: &str) -> Result<&'c str, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!("{path}: not a file of the tree")),
        Err(e) => Err(format!("{path}: {e}")),
    }
}

fn optional<'c>(corpus: &'c Corpus, path: &str) -> Result<Option<&'c str>, String> {
    corpus.text(path).map_err(|e| format!("{path}: {e}"))
}

/// `lib.rs` plus every module it declares that `live` does not gate.
fn plan_half_sources(corpus: &Corpus) -> Result<Vec<String>, String> {
    let lib = format!("{UPSTREAM}/lib.rs");
    let text = required(corpus, &lib)?;
    let mut files = vec![lib];
    for m in MOD.finditer(text) {
        let head = &text[..m.start()];
        let preceding = head.rsplit("\n\n").next().unwrap_or(head);
        if LIVE_GATE.is_match(preceding) {
            continue;
        }
        let candidate = format!("{UPSTREAM}/{}.rs", m.g(1));
        if optional(corpus, &candidate)?.is_some() {
            files.push(candidate);
        }
    }
    Ok(files)
}

/// Every `pub enum` in one text, with its variants in declaration order.
fn enums_of(text: &str) -> BTreeMap<String, Vec<String>> {
    let bytes = text.as_bytes();
    let mut found = BTreeMap::new();
    for m in PUB_ENUM.finditer(text) {
        let body_start = m.end();
        let mut depth = 1;
        let mut at = body_start;
        while at < bytes.len() && depth > 0 {
            match bytes[at] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        found.insert(m.g(1).to_string(), VARIANT.findall(&text[body_start..at]));
    }
    found
}

/// The enums a file of the plan half re-exports from a module of another crate.
fn reexported_enums(corpus: &Corpus, text: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut found = BTreeMap::new();
    for m in REEXPORT.finditer(text) {
        let listed = m
            .get(3)
            .filter(|g| !g.is_empty())
            .or(m.get(4))
            .unwrap_or("");
        let defining = format!("crates/{}/src/{}.rs", m.g(1).replace('_', "-"), m.g(2));
        let Some(source) = optional(corpus, &defining)? else {
            continue;
        };
        let defined = enums_of(source);
        for name in listed.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if let Some(variants) = defined.get(name) {
                found.insert(name.to_string(), variants.clone());
            }
        }
    }
    Ok(found)
}

fn problems(corpus: &Corpus, root: &str) -> Result<(Vec<String>, String), String> {
    let mut problems = Vec::new();
    let sources = plan_half_sources(corpus)?;
    let mut upstream: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &sources {
        let text = required(corpus, path)?;
        upstream.extend(enums_of(text));
        upstream.extend(reexported_enums(corpus, text)?);
    }
    let pairs: usize = upstream.values().map(Vec::len).sum();
    if upstream.is_empty() || pairs == 0 {
        problems.push(format!(
            "derived NO enum variants from wz-replay's plan half ({} source file(s) read). This \
             gate's subject is gone -- either the crate moved or the shapes this reads changed. \
             A population of zero is a failure, never a pass.",
            sources.len()
        ));
    }
    let header = required(corpus, HEADER)?;
    let abi = required(corpus, ABI)?;
    let mut mirrors: BTreeMap<&str, &str> = BTreeMap::new();
    for m in MIRRORS.finditer(header) {
        mirrors.insert(m.get(1).unwrap_or(""), m.get(2).unwrap_or(""));
    }
    let guards: BTreeSet<String> = INCLUDE_GUARD.findall(header).into_iter().collect();
    let defines: BTreeSet<String> = DEFINE
        .findall(header)
        .into_iter()
        .filter(|d| !guards.contains(d))
        .collect();
    let consts: BTreeSet<String> = PUB_CONST.findall(abi).into_iter().collect();
    let functions: BTreeSet<String> = FUNCTION.findall(header).into_iter().collect();

    for (name, variants) in &upstream {
        let Some(prefix) = mirrors.get(name.as_str()) else {
            problems.push(format!(
                "wz-replay's plan half declares `pub enum {name}` and {HEADER_NAME} carries no \
                 `WZ-ABI-MIRRORS: {name} -> ...` line. Every plan-half enum is mirrored by this \
                 ABI; if this one genuinely must not be, that is a decision to write down in \
                 tools/wz-verify/wz-verify/src/gates/capi_replay_vocabulary.rs rather than a line \
                 to leave out."
            ));
            continue;
        };
        if variants.is_empty() {
            problems.push(format!(
                "`pub enum {name}` parsed with NO variants -- this gate can no longer read it, \
                 so it is not grading it."
            ));
        }
        for variant in variants {
            let want = format!("{prefix}{}", screaming(variant));
            if !defines.contains(&want) {
                problems.push(format!(
                    "{name}::{variant} has no `#define {want}` in {HEADER_NAME}. A C consumer \
                     will receive that value and its header does not name it."
                ));
            }
            if !consts.contains(&want) {
                problems.push(format!(
                    "{name}::{variant} has no `pub const {want}` in {ABI_NAME}."
                ));
            }
        }
    }
    if consts.is_empty() {
        problems.push(format!(
            "derived NO `pub const WZ_REPLAY_*` from {root}/{ABI}. Population of zero is a \
             failure."
        ));
    }
    if defines.is_empty() {
        problems.push(format!(
            "derived NO `#define WZ_REPLAY_*` from {root}/{HEADER}. Population of zero is a \
             failure."
        ));
    }
    let answered = |name: &str| functions.contains(&name.to_lowercase());
    let twins: BTreeSet<String> = consts
        .iter()
        .filter(|name| answered(name))
        .filter_map(|name| name.strip_suffix("_VERSION"))
        .map(|stem| format!("{stem}_REVISION"))
        .collect();
    for name in consts.difference(&defines) {
        if answered(name) {
            continue;
        }
        problems.push(format!(
            "{ABI_NAME} exports `{name}` and {HEADER_NAME} does not define it. The header is \
             what a linking product reads, and it is the only one of the two that ships."
        ));
    }
    for name in twins.difference(&defines) {
        problems.push(format!(
            "{ABI_NAME} has a constant a function answers and {HEADER_NAME} does not define its \
             macro twin `{name}`. Without it a consumer can ask only what it is RUNNING \
             against and has to keep its own copy of the number to compare with, which goes \
             stale with no signal."
        ));
    }
    for name in defines
        .iter()
        .filter(|d| !consts.contains(*d) && !twins.contains(*d))
    {
        problems.push(format!(
            "{HEADER_NAME} defines `{name}` and {ABI_NAME} has no such `pub const`. A header \
             constant with nothing behind it is one a consumer can compile against and never \
             receive."
        ));
    }
    let ok = format!(
        "capi-replay-vocabulary: OK -- {} plan-half enum(s), {pairs} variant(s), {} constant(s), \
         mirrored in {ABI_NAME} and {HEADER_NAME}",
        upstream.len(),
        consts.len()
    );
    Ok((problems, ok))
}

fn check(corpus: &Corpus, root: &str) -> Report {
    let mut report = Report::default();
    match problems(corpus, root) {
        Ok((problems, ok)) if problems.is_empty() => report.out(ok),
        Ok((problems, _)) => {
            report.code = 1;
            report.out("capi-replay-vocabulary: FAIL");
            for problem in problems {
                report.out(format!("  - {problem}"));
            }
        }
        Err(e) => {
            report.code = 1;
            report.out(format!("capi-replay-vocabulary: FAIL -- {e}"));
        }
    }
    report
}

fn run(cx: &Context) -> Report {
    match cx.corpus() {
        Ok(corpus) => check(corpus, &cx.root().display().to_string()),
        Err(e) => {
            let mut report = Report {
                code: 1,
                ..Report::default()
            };
            report.out(format!("capi-replay-vocabulary: FAIL -- {e}"));
            report
        }
    }
}

/// The gate.
pub struct CapiReplayVocabulary;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CapiReplayVocabulary;

impl Gate for CapiReplayVocabulary {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify capi_replay_vocabulary")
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
        run(cx)
    }

    /// The script has no selftest: `--selftest` runs its check.
    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        run(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "capi_replay_vocabulary");
    }

    const LIB: &str = "//! Plan.\npub mod plan;\n\n#[cfg(feature = \"live\")]\npub mod live;\n\
                       pub use wz_workload::pacing::{Timing, Pacing};\n";
    const PLAN: &str = "pub enum Mutation {\n    /// Doc.\n    FlipBit { at: usize },\n    \
                        #[default]\n    Drop,\n}\n";
    const LIVE: &str = "pub enum Session {\n    Open,\n}\n";
    const PACING: &str = "pub enum Timing {\n    Recorded,\n    Fixed(u64),\n}\n\
                          pub struct Pacing {\n    pub at: u64,\n}\n";
    const ABI_TEXT: &str = "pub const WZ_REPLAY_MUTATION_FLIP_BIT: i32 = 0;\n\
                            pub const WZ_REPLAY_MUTATION_DROP: i32 = 1;\n\
                            pub const WZ_REPLAY_TIMING_RECORDED: i32 = 0;\n\
                            pub const WZ_REPLAY_TIMING_FIXED: i32 = 1;\n\
                            pub const WZ_REPLAY_ABI_VERSION: u32 = 3;\n";
    const HEADER_TEXT: &str = "#ifndef WZ_REPLAY_H\n#define WZ_REPLAY_H\n\
                               /* WZ-ABI-MIRRORS: Mutation -> WZ_REPLAY_MUTATION_ */\n\
                               /* WZ-ABI-MIRRORS: Timing -> WZ_REPLAY_TIMING_ */\n\
                               #define WZ_REPLAY_MUTATION_FLIP_BIT 0\n\
                               #define WZ_REPLAY_MUTATION_DROP 1\n\
                               #define WZ_REPLAY_TIMING_RECORDED 0\n\
                               #define WZ_REPLAY_TIMING_FIXED 1\n\
                               #define WZ_REPLAY_ABI_REVISION 3\n\
                               uint32_t wz_replay_abi_version(void);\n#endif\n";

    fn tree(abi: &str, header: &str) -> Corpus {
        Corpus::in_memory([
            ("crates/wz-replay/src/lib.rs", LIB),
            ("crates/wz-replay/src/plan.rs", PLAN),
            ("crates/wz-replay/src/live.rs", LIVE),
            ("crates/wz-workload/src/pacing.rs", PACING),
            (ABI, abi),
            (HEADER, header),
        ])
    }

    fn findings(abi: &str, header: &str) -> Vec<String> {
        problems(&tree(abi, header), "/r").unwrap().0
    }

    #[test]
    fn capi_replay_vocabulary_holds_a_mirrored_tree() {
        let report = check(&tree(ABI_TEXT, HEADER_TEXT), "/r");
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "capi-replay-vocabulary: OK -- 2 plan-half enum(s), 4 variant(s), 5 constant(s), \
             mirrored in lib.rs and wz_replay.h\n"
        );
    }

    #[test]
    fn capi_replay_vocabulary_derives_the_plan_half() {
        let corpus = tree(ABI_TEXT, HEADER_TEXT);
        assert_eq!(
            plan_half_sources(&corpus).unwrap(),
            vec![
                "crates/wz-replay/src/lib.rs",
                "crates/wz-replay/src/plan.rs"
            ]
        );
        assert_eq!(
            enums_of(PLAN).get("Mutation"),
            Some(&vec!["FlipBit".to_string(), "Drop".to_string()])
        );
        assert_eq!(screaming("FlipBit"), "FLIP_BIT");
        assert_eq!(screaming("X25519Key"), "X25519_KEY");
    }

    #[test]
    fn capi_replay_vocabulary_refuses_a_variant_the_header_does_not_name() {
        let header = HEADER_TEXT.replace("#define WZ_REPLAY_MUTATION_DROP 1\n", "");
        assert_eq!(
            findings(ABI_TEXT, &header),
            vec![
                "Mutation::Drop has no `#define WZ_REPLAY_MUTATION_DROP` in wz_replay.h. A C \
                 consumer will receive that value and its header does not name it.",
                "lib.rs exports `WZ_REPLAY_MUTATION_DROP` and wz_replay.h does not define it. \
                 The header is what a linking product reads, and it is the only one of the two \
                 that ships.",
            ]
        );
    }

    #[test]
    fn capi_replay_vocabulary_refuses_an_unmirrored_enum_and_a_stray_define() {
        let header = HEADER_TEXT
            .replace("/* WZ-ABI-MIRRORS: Timing -> WZ_REPLAY_TIMING_ */\n", "")
            .replace("#endif\n", "#define WZ_REPLAY_EXTRA 9\n#endif\n");
        let got = findings(ABI_TEXT, &header);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].starts_with(
            "wz-replay's plan half declares `pub enum Timing` and wz_replay.h carries no"
        ));
        assert!(got[1].starts_with("wz_replay.h defines `WZ_REPLAY_EXTRA` and lib.rs has no"));
    }

    #[test]
    fn capi_replay_vocabulary_demands_the_macro_twin() {
        let header = HEADER_TEXT.replace("#define WZ_REPLAY_ABI_REVISION 3\n", "");
        let got = findings(ABI_TEXT, &header);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("does not define its macro twin `WZ_REPLAY_ABI_REVISION`"));
    }

    #[test]
    fn capi_replay_vocabulary_refuses_an_empty_population() {
        let corpus = Corpus::in_memory([
            ("crates/wz-replay/src/lib.rs", "//! Nothing.\n"),
            (ABI, ""),
            (HEADER, "#ifndef WZ_REPLAY_H\n#define WZ_REPLAY_H\n#endif\n"),
        ]);
        let report = check(&corpus, "/r");
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "capi-replay-vocabulary: FAIL\n  - derived NO enum variants from wz-replay's plan \
             half (1 source file(s) read). This gate's subject is gone -- either the crate moved \
             or the shapes this reads changed. A population of zero is a failure, never a \
             pass.\n  - derived NO `pub const WZ_REPLAY_*` from \
             /r/crates/wz-capi-replay/src/lib.rs. Population of zero is a failure.\n  - derived \
             NO `#define WZ_REPLAY_*` from /r/crates/wz-capi-replay/include/wz_replay.h. \
             Population of zero is a failure.\n"
        );
    }
}
