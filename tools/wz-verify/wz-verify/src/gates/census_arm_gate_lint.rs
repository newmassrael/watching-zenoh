// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `census-arm-gate`: a census arm of `DroppedFrameCensus::absorb` is gated like its
//! `InboundFrame` variant, less what the `passive_messages` module gate already supplies.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh census_arm_gate_lint`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A census arm of `DroppedFrameCensus::absorb` (`passive_messages.rs`) is gated like its
//! `InboundFrame` variant (`inbound.rs`), less the features the `passive_messages` module gate
//! already supplies: an arm needs its own `#[cfg]` exactly when its variant's feature is one the
//! module gate does not supply. The invariant is a statement about the gates themselves, so it is
//! read from them rather than found by a build that happens to turn the feature off.
//!
//! The script reads no argument and has no `--selftest`: whatever its argv, it runs the check.
//! So this gate's `main` runs the check for any argv, and its `selftest` is the check too; the
//! rules are driven over fixtures by the cargo tests below.
//!
//! # Differences from the script
//!
//! 1. A file that is not UTF-8 is read with its invalid bytes replaced, where the script ends
//!    with a traceback; a corpus that cannot be read ends with
//!    `census-arm-gate: cannot read <path>` on stderr, exit 1, the script's line for a missing
//!    file.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/inbound.rs",
        "crates/wz-session-core/src/lib.rs",
        "crates/wz-session-core/src/passive_messages.rs",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const INBOUND: &str = "crates/wz-session-core/src/inbound.rs";
const CENSUS: &str = "crates/wz-session-core/src/passive_messages.rs";
const LIB: &str = "crates/wz-session-core/src/lib.rs";

/// The variant list, anchored on both ends.
static ENUM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"pub enum InboundFrame \{(?P<body>.*?)\n\}", pyre::S));
/// The `pub mod passive_messages;` declaration together with its own gate.
static MODULE_GATE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[cfg\(all\((?P<feats>[^)]*)\)\)\]\s*\npub mod passive_messages;",
        pyre::S,
    )
});
static FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"feature\s*=\s*"([a-z0-9-]+)""#, pyre::NONE));
static VARIANT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?P<gate>(?:^[ \t]*#\[cfg\([^\]]*\)\]\n)*)^[ \t]{4}(?P<name>[A-Z][A-Za-z0-9]*)\s*[{,]",
        pyre::M,
    )
});
static ARM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?P<gate>(?:^[ \t]*#\[cfg\([^\]]*\)\]\n)*)^[ \t]*Ok\(crate::inbound::InboundFrame::(?P<name>[A-Z][A-Za-z0-9]*)",
        pyre::M,
    )
});

/// The single feature a gate names, `alloc` set aside; none for no gate. A gate naming more
/// is the script's `SystemExit`.
fn feature_of(gate: &str) -> Result<Option<String>, String> {
    if py::strip(gate).is_empty() {
        return Ok(None);
    }
    let feats: Vec<String> = FEATURE
        .findall(gate)
        .into_iter()
        .filter(|f| f != "alloc")
        .collect();
    match feats.len() {
        0 => Ok(None),
        1 => Ok(feats.into_iter().next()),
        n => Err(format!(
            "census-arm-gate: a gate names {n} feature(s) and this rule reads exactly one: {}",
            py_str(py::strip(gate))
        )),
    }
}

/// `{name: feature_of(gate)}` over a pattern's matches: a later match of a name replaces the
/// earlier one's value and keeps its place.
fn gates_of(pattern: &Re, text: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for m in pattern.finditer(text) {
        let feature = feature_of(m.g(1))?;
        let name = m.g(2);
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = feature,
            None => out.push((name.to_string(), feature)),
        }
    }
    Ok(out)
}

fn quoted(feature: &Option<String>) -> String {
    feature.clone().unwrap_or_else(|| "None".to_string())
}

/// The check over the three texts.
fn judge(inbound: &str, census: &str, lib: &str) -> Report {
    let Some(enum_body) = ENUM.search(inbound) else {
        return Report::refused(
            "census-arm-gate: cannot find `pub enum InboundFrame { .. }` -- re-anchor this \
             regex on whatever it is called now",
        );
    };
    let Some(module_gate) = MODULE_GATE.search(lib) else {
        return Report::refused(
            "census-arm-gate: cannot find the `pub mod passive_messages;` gate -- the arms \
             below cannot be judged without knowing what the module already requires",
        );
    };
    let mut supplied = FEATURE.findall(module_gate.g(1));
    supplied.sort();
    supplied.dedup();
    let (variants, arms) = match (gates_of(&VARIANT, enum_body.g(1)), gates_of(&ARM, census)) {
        (Err(e), _) | (Ok(_), Err(e)) => return Report::refused(e),
        (Ok(variants), Ok(arms)) => (variants, arms),
    };
    if variants.is_empty() {
        return Report::refused("census-arm-gate: no variants matched -- the sweep is dead");
    }
    if arms.is_empty() {
        return Report::refused("census-arm-gate: no census arms matched -- the sweep is dead");
    }
    if supplied.is_empty() {
        return Report::refused("census-arm-gate: the module gate names no feature");
    }
    let mut failures = Vec::new();
    for (name, arm_gate) in &arms {
        let Some((_, variant_gate)) = variants.iter().find(|(n, _)| n == name) else {
            failures.push(format!(
                "`absorb` counts `InboundFrame::{name}` and the enum has no such variant"
            ));
            continue;
        };
        let want = variant_gate.clone().filter(|w| !supplied.contains(w));
        if want == *arm_gate {
            continue;
        }
        match (&want, arm_gate) {
            (None, _) => failures.push(format!(
                "the `{name}` arm is gated on `{}` and its variant needs no such gate here -- \
                 the arm would stop counting a variant that is still in the build",
                quoted(arm_gate)
            )),
            (Some(want), None) => failures.push(format!(
                "`InboundFrame::{name}` is gated on `{want}` and the `absorb` arm naming it is \
                 not, and `{want}` is not one of the features the module already requires -- the \
                 two gates move together or the build breaks only in the profiles that turn it off"
            )),
            (Some(want), Some(arm_gate)) => failures.push(format!(
                "the `{name}` arm is gated on `{arm_gate}` and its variant on `{want}`"
            )),
        }
    }
    for (name, _) in &variants {
        if name != "Unknown" && !arms.iter().any(|(n, _)| n == name) {
            failures.push(format!(
                "`InboundFrame::{name}` has no `absorb` arm -- a variant this census cannot see \
                 is a message it silently miscounts"
            ));
        }
    }
    let mut report = Report::default();
    for line in &failures {
        report.out(format!("  FAIL {line}"));
    }
    report.out(format!(
        "census-arm-gate: {} variant(s), {} census arm(s), module gate supplies {}",
        variants.len(),
        arms.len(),
        supplied.join(", ")
    ));
    report.code = u8::from(!failures.is_empty());
    report
}

fn check(corpus: &Corpus, root: &str) -> Report {
    let mut texts = Vec::new();
    for path in [INBOUND, CENSUS, LIB] {
        match corpus.text(path) {
            Ok(Some(text)) => texts.push(text),
            _ => return Report::refused(format!("census-arm-gate: cannot read {root}/{path}")),
        }
    }
    judge(texts[0], texts[1], texts[2])
}

fn run(cx: &Context) -> Report {
    let root = cx.root().display().to_string();
    match cx.corpus() {
        Ok(corpus) => check(corpus, &root),
        Err(_) => Report::refused(format!("census-arm-gate: cannot read {root}/{INBOUND}")),
    }
}

/// The gate.
pub struct CensusArmGateLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CensusArmGateLint;

impl Gate for CensusArmGateLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify census_arm_gate_lint")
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
        assert_eq!(super::GATE.name(), "census_arm_gate_lint");
    }

    const LIB_TEXT: &str = "#[cfg(all(feature = \"alloc\", feature = \"codec-frame\"))]\n\
                            pub mod passive_messages;\n";
    const INBOUND_TEXT: &str = "pub enum InboundFrame {\n    Frame { sn: u32 },\n    \
                                #[cfg(feature = \"codec-join\")]\n    Join { body: JoinBody },\n    \
                                #[cfg(feature = \"codec-frame\")]\n    Fragment,\n    Oam,\n    \
                                Unknown,\n}\n";
    const CENSUS_TEXT: &str = "fn absorb() {\n    match x {\n        \
                               Ok(crate::inbound::InboundFrame::Frame { .. }) => {}\n        \
                               #[cfg(feature = \"codec-join\")]\n        \
                               Ok(crate::inbound::InboundFrame::Join(_)) => {}\n        \
                               Ok(crate::inbound::InboundFrame::Fragment) => {}\n        \
                               Ok(crate::inbound::InboundFrame::Oam) => {}\n    }\n}\n";

    #[test]
    fn census_arm_gate_holds_matching_gates_less_the_module_s() {
        let report = judge(INBOUND_TEXT, CENSUS_TEXT, LIB_TEXT);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "census-arm-gate: 5 variant(s), 4 census arm(s), module gate supplies alloc, \
             codec-frame\n"
        );
    }

    #[test]
    fn census_arm_gate_refuses_each_drift() {
        let census = CENSUS_TEXT
            .replace("        #[cfg(feature = \"codec-join\")]\n", "")
            .replace(
                "        Ok(crate::inbound::InboundFrame::Fragment)",
                "        #[cfg(feature = \"codec-fragment\")]\n        \
                 Ok(crate::inbound::InboundFrame::Fragment)",
            )
            .replace("InboundFrame::Oam)", "InboundFrame::Ghost)");
        let report = judge(INBOUND_TEXT, &census, LIB_TEXT);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "  FAIL `InboundFrame::Join` is gated on `codec-join` and the `absorb` arm naming \
             it is not, and `codec-join` is not one of the features the module already requires \
             -- the two gates move together or the build breaks only in the profiles that turn \
             it off\n  FAIL the `Fragment` arm is gated on `codec-fragment` and its variant \
             needs no such gate here -- the arm would stop counting a variant that is still in \
             the build\n  FAIL `absorb` counts `InboundFrame::Ghost` and the enum has no such \
             variant\n  FAIL `InboundFrame::Oam` has no `absorb` arm -- a variant this census \
             cannot see is a message it silently miscounts\ncensus-arm-gate: 5 variant(s), 4 \
             census arm(s), module gate supplies alloc, codec-frame\n"
        );
    }

    #[test]
    fn census_arm_gate_reads_one_feature_a_gate() {
        assert_eq!(feature_of("  \n"), Ok(None));
        assert_eq!(
            feature_of("#[cfg(all(feature = \"alloc\", feature = \"codec-join\"))]\n"),
            Ok(Some("codec-join".to_string()))
        );
        assert_eq!(
            feature_of("#[cfg(any(feature = \"a\", feature = \"b\"))]\n"),
            Err(
                "census-arm-gate: a gate names 2 feature(s) and this rule reads exactly one: \
                 '#[cfg(any(feature = \"a\", feature = \"b\"))]'"
                    .to_string()
            )
        );
    }

    #[test]
    fn census_arm_gate_refuses_a_dead_sweep() {
        let none = judge("pub enum Other {\n}\n", CENSUS_TEXT, LIB_TEXT);
        assert!(none
            .stderr
            .starts_with("census-arm-gate: cannot find `pub enum InboundFrame"));
        let no_arms = judge(INBOUND_TEXT, "fn absorb() {}\n", LIB_TEXT);
        assert_eq!(
            no_arms.stderr,
            "census-arm-gate: no census arms matched -- the sweep is dead\n"
        );
        let missing = check(&Corpus::in_memory([(LIB, LIB_TEXT)]), "/r");
        assert_eq!(
            missing.stderr,
            "census-arm-gate: cannot read /r/crates/wz-session-core/src/inbound.rs\n"
        );
    }
}
