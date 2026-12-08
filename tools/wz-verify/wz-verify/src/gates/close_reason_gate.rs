// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `close-reason`: the discriminants of wz's `CloseReason` are the numbers upstream's `reason`
//! module gives the same reasons, and zenoh-pico's `_Z_CLOSE_*` defines agree with upstream.
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh close_reason_gate`. It is the port of the script of the same name, whose
//! output it gave byte for byte; that script is deleted, and the rule is this file's. The pinned
//! checkout is [`pinned`]'s, the anchor gate's resolver, as the script delegated to it. The script
//! read its argv by hand (`--selftest`, `--check`, `--require`, any order), and so does this port:
//! it always runs its selftest first.
//!
//! # The rule
//!
//! wz's `CloseReason` numbers are upstream's. Upstream names the reason byte's values in one place,
//! `commons/zenoh-protocol/src/transport/close.rs` @ `pub const UNRESPONSIVE`; each upper-case
//! const is matched by name to the
//! camel-case variant of wz's enum (`crates/wz-session-core/src/close_reason.rs`), whose
//! discriminants go onto the wire unchanged. A reason upstream has and wz lacks, a variant upstream
//! lacks, and a number that differs are each a finding, and so is either side yielding no entry,
//! since a parser that matched nothing reads like an enum that matches everything.
//!
//! # Differences from the script
//! 1. The zenoh-pico header is the file at the submodule's own HEAD (`Corpus::submodule`),
//!    where the script reads its working tree; an uninitialised submodule defers in both.
//! 2. A missing `close_reason.rs` reads as no variant (a finding), where the script dies with a
//!    traceback.
//! 3. A decimal number with a leading zero (`03`) is read as its value, where `int(token, 0)`
//!    raises.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::rust_comments::strip_comments;
use crate::gates::upstream_citation_anchor_gate::{pinned, Pin};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/close_reason.rs",
        "scripts/lib/upstream_feature_census.py",
        "vendor/zenoh-pico",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &[
        "the checkout of vendor/zenoh-pico",
        "the location of the tree",
        "the pinned upstream checkout",
    ],
};

const LABEL: &str = "close-reason";
/// The upstream file, in segments, so no literal here reads as a citation.
const UPSTREAM_PARTS: [&str; 5] = ["commons", "zenoh-protocol", "src", "transport", "close.rs"];
pub const WZ_REL: &str = "crates/wz-session-core/src/close_reason.rs";
const PICO_MODULE: &str = "vendor/zenoh-pico";
const PICO_HEADER: &str = "include/zenoh-pico/protocol/definitions/transport.h";

/// The one pico name that is not upstream's spelling of the same reason.
const PICO_ALIAS: [(&str, &str); 1] = [("MAX_TRANSPORTS", "MAX_SESSIONS")];

static UPSTREAM_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub\s+const\s+([A-Z][A-Z0-9_]*)\s*:\s*u8\s*=\s*(0x[0-9A-Fa-f]+|\d+)\s*;",
        pyre::NONE,
    )
});
static WZ_VARIANT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*([A-Z][A-Za-z0-9]*)\s*=\s*(0x[0-9A-Fa-f]+|\d+)\s*,",
        pyre::M,
    )
});
static PICO_DEFINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^#define\s+_Z_CLOSE_([A-Z][A-Z0-9_]*)\s+(0x[0-9A-Fa-f]+|\d+)\s*$",
        pyre::M,
    )
});

/// Names and numbers, in the order the source gives them; a name given twice keeps its first
/// place and its last number, as a dict does.
pub type Reasons = Vec<(String, i64)>;

fn upstream_rel() -> String {
    UPSTREAM_PARTS.join("/")
}

/// `int(token, 0)` of a `0x..` or decimal token.
fn int_of(token: &str) -> i64 {
    match token.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).unwrap_or_default(),
        None => token.parse().unwrap_or_default(),
    }
}

fn collect(re: &Re, text: &str) -> Reasons {
    let mut out: Reasons = Vec::new();
    for m in re.finditer(text) {
        let (name, value) = (m.g(1), int_of(m.g(2)));
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value,
            None => out.push((name.to_string(), value)),
        }
    }
    out
}

fn get(reasons: &Reasons, name: &str) -> Option<i64> {
    reasons.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// The text between the `{` of the first `marker` and the next `}`.
fn block<'s>(clean: &'s str, marker: &str) -> Option<&'s str> {
    let at = clean.find(marker)?;
    let start = at + clean[at..].find('{')?;
    let end = clean[start..].find('}').map_or(clean.len(), |k| start + k);
    Some(&clean[start + 1..end])
}

/// `pub const NAME: u8 = N;` inside upstream's `pub mod reason { .. }`.
pub fn upstream_reasons(text: &str) -> Reasons {
    let clean = strip_comments(text, true);
    block(&clean, "pub mod reason {").map_or_else(Vec::new, |body| collect(&UPSTREAM_CONST, body))
}

/// `Name = N,` variants of `pub enum CloseReason { .. }`, by Rust name.
pub fn wz_reasons(text: &str) -> Reasons {
    let clean = strip_comments(text, true);
    block(&clean, "pub enum CloseReason {").map_or_else(Vec::new, |body| collect(&WZ_VARIANT, body))
}

/// `#define _Z_CLOSE_NAME 0xNN`: pico's close reasons, by upstream-style name.
pub fn pico_reasons(text: &str) -> Reasons {
    collect(&PICO_DEFINE, text)
}

/// `MAX_SESSIONS` -> `MaxSessions`.
pub fn camel(upper_snake: &str) -> String {
    upper_snake
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        })
        .collect()
}

pub fn grade_wz(upstream: &Reasons, wz: &Reasons) -> Vec<String> {
    let mut findings = Vec::new();
    if upstream.is_empty() {
        findings.push(
            "upstream's `reason` module yielded no constant -- nothing was graded".to_string(),
        );
    }
    if wz.is_empty() {
        findings.push("wz's `CloseReason` yielded no variant -- nothing was graded".to_string());
    }
    if !findings.is_empty() {
        return findings;
    }
    let mut want: Vec<(String, (&str, i64))> = Vec::new();
    for (name, value) in upstream {
        let variant = camel(name);
        match want.iter_mut().find(|(v, _)| *v == variant) {
            Some(slot) => slot.1 = (name, *value),
            None => want.push((variant, (name, *value))),
        }
    }
    want.sort_by(|a, b| a.0.cmp(&b.0));
    for (variant, (name, value)) in &want {
        match get(wz, variant) {
            None => findings.push(format!(
                "upstream has {name} = {value} and `CloseReason` has no `{variant}`: a reader naming a received reason would have nothing to name it with"
            )),
            Some(have) if have != *value => findings.push(format!(
                "`CloseReason::{variant}` is {have} and upstream's {name} is {value}: the byte wz writes is not the reason upstream reads"
            )),
            Some(_) => {}
        }
    }
    let mut sorted_wz: Vec<&(String, i64)> = wz.iter().collect();
    sorted_wz.sort();
    for (variant, value) in sorted_wz {
        if !want.iter().any(|(v, _)| v == variant) {
            findings.push(format!(
                "`CloseReason::{variant}` = {value} has no upstream `reason` constant of that name"
            ));
        }
    }
    findings
}

pub fn grade_pico(upstream: &Reasons, pico: &Reasons) -> Vec<String> {
    if pico.is_empty() {
        return vec![
            "pico's header yielded no `_Z_CLOSE_*` define -- nothing was graded".to_string(),
        ];
    }
    let mut findings = Vec::new();
    let mut sorted_pico: Vec<&(String, i64)> = pico.iter().collect();
    sorted_pico.sort();
    for (name, value) in sorted_pico {
        let up_name = PICO_ALIAS
            .iter()
            .find(|(alias, _)| alias == name)
            .map_or(name.as_str(), |(_, up)| up);
        match get(upstream, up_name) {
            None => findings.push(format!(
                "pico's _Z_CLOSE_{name} has no upstream constant {up_name}"
            )),
            Some(up) if up != *value => findings.push(format!(
                "pico's _Z_CLOSE_{name} is {value} and upstream's {up_name} is {up}"
            )),
            Some(_) => {}
        }
    }
    findings
}

pub const SELFTEST_UP: &str = "\npub mod reason {\n    // pub const COMMENTED: u8 = 9;\n    pub const GENERIC: u8 = 0x00;\n    pub const MAX_SESSIONS: u8 = 0x03;\n    pub const UNRESPONSIVE: u8 = 0x06;\n}\n";
pub const SELFTEST_WZ: &str = "\npub enum CloseReason {\n    /// Fake = 9, in prose\n    #[default]\n    Generic = 0,\n    MaxSessions = 3,\n    Unresponsive = 6,\n}\n";
pub const SELFTEST_PICO: &str =
    "\n#define _Z_CLOSE_GENERIC 0x00\n#define _Z_CLOSE_MAX_TRANSPORTS 0x03\n";

/// `repr()` of a `{name: number}` dict.
fn repr(reasons: &Reasons) -> String {
    let items: Vec<String> = reasons
        .iter()
        .map(|(n, v)| format!("{}: {v}", py::py_repr_str(n)))
        .collect();
    format!("{{{}}}", items.join(", "))
}

fn reasons(items: &[(&str, i64)]) -> Reasons {
    items.iter().map(|(n, v)| (n.to_string(), *v)).collect()
}

/// `{**base, name: value, ...}`.
fn with(base: &Reasons, extra: &[(&str, i64)]) -> Reasons {
    let mut out = base.clone();
    for (name, value) in extra {
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = *value,
            None => out.push((name.to_string(), *value)),
        }
    }
    out
}

/// The script's selftest: what failed, by line.
pub fn selftest() -> Vec<String> {
    let mut bad = Vec::new();
    let up = upstream_reasons(SELFTEST_UP);
    let wz = wz_reasons(SELFTEST_WZ);
    let pico = pico_reasons(SELFTEST_PICO);
    if up != reasons(&[("GENERIC", 0), ("MAX_SESSIONS", 3), ("UNRESPONSIVE", 6)]) {
        bad.push(format!(
            "upstream parse read {}: a commented-out constant must not count",
            repr(&up)
        ));
    }
    if wz != reasons(&[("Generic", 0), ("MaxSessions", 3), ("Unresponsive", 6)]) {
        bad.push(format!(
            "wz parse read {}: a variant-shaped phrase in a doc comment must not count",
            repr(&wz)
        ));
    }
    if pico != reasons(&[("GENERIC", 0), ("MAX_TRANSPORTS", 3)]) {
        bad.push(format!("pico parse read {}", repr(&pico)));
    }
    let wz_cases: [(&str, Reasons, Reasons, usize); 7] = [
        ("matching tables", up.clone(), wz.clone(), 0),
        (
            "two values swapped",
            up.clone(),
            with(&wz, &[("MaxSessions", 6), ("Unresponsive", 3)]),
            2,
        ),
        (
            "a wz value shifted",
            up.clone(),
            with(&wz, &[("Unresponsive", 3)]),
            1,
        ),
        (
            "an upstream reason with no variant",
            with(&up, &[("MAX_LINKS", 4)]),
            wz.clone(),
            1,
        ),
        (
            "a variant upstream does not have",
            up.clone(),
            with(&wz, &[("Extra", 9)]),
            1,
        ),
        ("an empty upstream population", Vec::new(), wz.clone(), 1),
        ("an empty wz population", up.clone(), Vec::new(), 1),
    ];
    for (name, u, w, want) in &wz_cases {
        let got = grade_wz(u, w).len();
        if got != *want {
            bad.push(format!("wz leg, {name}: {got} finding(s), want {want}"));
        }
    }
    let pico_cases: [(&str, Reasons, usize); 5] = [
        ("pico agrees through the alias", pico.clone(), 0),
        (
            "pico number differs",
            with(&pico, &[("MAX_TRANSPORTS", 4)]),
            1,
        ),
        (
            "pico name upstream lacks",
            with(&pico, &[("WRITE_ERROR", 6)]),
            1,
        ),
        ("pico has fewer reasons", reasons(&[("GENERIC", 0)]), 0),
        ("an empty pico population", Vec::new(), 1),
    ];
    for (name, p, want) in &pico_cases {
        let got = grade_pico(&up, p).len();
        if got != *want {
            bad.push(format!("pico leg, {name}: {got} finding(s), want {want}"));
        }
    }
    bad
}

/// The vendored pico header: `Ok(None)` when the submodule is not checked out.
fn pico_header(corpus: &Corpus) -> Result<Option<String>, String> {
    let Some(sub) = corpus.submodule(PICO_MODULE).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let text = sub.text(PICO_HEADER).map_err(|e| e.to_string())?;
    Ok(text.map(py::universal_newlines))
}

/// The run over `argv` (without the program name), with the tree's sources.
pub fn run(
    argv: &[String],
    wz_text: Option<&str>,
    pin: Option<&Pin>,
    pico: Result<Option<String>, String>,
) -> Report {
    let mut report = Report::default();
    let args: BTreeSet<&str> = argv.iter().map(String::as_str).collect();
    let unknown: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| !["--selftest", "--check", "--require"].contains(a))
        .collect();
    if !unknown.is_empty() {
        report.err(format!(
            "{LABEL}: unknown argument(s) {}",
            py_str_list(&unknown)
        ));
        report.code = 2;
        return report;
    }
    let bad = selftest();
    if !bad.is_empty() {
        for b in &bad {
            report.err(format!("  {LABEL}: selftest FAIL -- {b}"));
        }
        report.code = 1;
        return report;
    }
    if args.contains("--selftest") {
        report.out(format!("{LABEL}: selftest ok"));
        return report;
    }
    let require = args.contains("--require");
    let deferred = |report: &mut Report, what: &str| -> u8 {
        let msg = format!("{LABEL}: DEFERRED -- {what}; this is NOT a pass.");
        if require {
            report.err(msg.replace("DEFERRED", "FAIL"));
            return 1;
        }
        report.out(format!("  {msg}"));
        0
    };
    let Some(pin) = pin else {
        report.code = deferred(
            &mut report,
            "no pinned zenoh source tree, so upstream's close reasons could not be read; point ZENOHD_SRC at a checkout of the pin, or run the lane that provisions one",
        );
        return report;
    };
    let rel = upstream_rel();
    if !pin.is_file(&rel) {
        report.err(format!("{LABEL}: FAIL -- the pinned checkout has no {rel}"));
        report.code = 1;
        return report;
    }
    let up = upstream_reasons(&pin.text(&rel));
    let wz = wz_reasons(wz_text.unwrap_or_default());
    let mut findings = grade_wz(&up, &wz);
    report.out(format!(
        "{LABEL}: upstream names {} reason(s); CloseReason has {}",
        up.len(),
        wz.len()
    ));
    let mut pico_note = String::new();
    match pico {
        Ok(Some(text)) => {
            let pico = pico_reasons(&text);
            findings.extend(grade_pico(&up, &pico));
            pico_note = format!("; pico's {} define(s) agree", pico.len());
        }
        Ok(None) => {
            let rc = deferred(
                &mut report,
                "the zenoh-pico submodule is not initialised, so its leg was not graded",
            );
            if rc != 0 {
                report.code = rc;
                return report;
            }
        }
        Err(e) => {
            report.err(format!("{LABEL}: FAIL -- {e}"));
            report.code = 1;
            return report;
        }
    }
    for f in &findings {
        report.out(format!("  FAIL {f}"));
    }
    if !findings.is_empty() {
        report.out(format!("{LABEL}: FAIL -- {} finding(s)", findings.len()));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "{LABEL}: ok -- every reason byte wz writes is the one upstream reads{pico_note}"
    ));
    report
}

/// The gate.
pub struct CloseReasonGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CloseReasonGate;

impl Gate for CloseReasonGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify close_reason_gate")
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
        self.main(cx, &[])
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let corpus = cx.corpus().ok();
        let wz_text = corpus
            .and_then(|c| c.text(WZ_REL).ok().flatten())
            .map(py::universal_newlines);
        let pico = match corpus {
            Some(corpus) => pico_header(corpus),
            None => Ok(None),
        };
        let needs_pin = !argv.iter().any(|a| a == "--selftest");
        let pin = if needs_pin {
            pinned(cx).ok().flatten()
        } else {
            None
        };
        run(argv, wz_text.as_deref(), pin.as_ref(), pico)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "close_reason_gate");
    }

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn close_reason_gate_selftest_passes() {
        assert_eq!(selftest(), Vec::<String>::new());
        let report = run(&argv(&["--selftest"]), None, None, Ok(None));
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "close-reason: selftest ok\n")
        );
    }

    #[test]
    fn close_reason_gate_defers_without_a_checkout_and_fails_when_required() {
        let quiet = run(&argv(&["--check"]), Some(SELFTEST_WZ), None, Ok(None));
        assert_eq!(quiet.code, 0);
        assert!(quiet
            .stdout
            .starts_with("  close-reason: DEFERRED -- no pinned zenoh source tree"));
        let loud = run(
            &argv(&["--check", "--require"]),
            Some(SELFTEST_WZ),
            None,
            Ok(None),
        );
        assert_eq!(loud.code, 1);
        assert!(loud
            .stderr
            .starts_with("close-reason: FAIL -- no pinned zenoh source tree"));
    }

    #[test]
    fn close_reason_gate_refuses_an_unknown_argument_by_its_sorted_list() {
        let report = run(&argv(&["--z", "--a", "--check"]), None, None, Ok(None));
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "close-reason: unknown argument(s) ['--a', '--z']\n"
        );
    }

    #[test]
    fn close_reason_gate_names_a_swapped_number_in_both_directions() {
        let up = upstream_reasons(SELFTEST_UP);
        let wz = with(
            &wz_reasons(SELFTEST_WZ),
            &[("MaxSessions", 6), ("Unresponsive", 3)],
        );
        assert_eq!(
            grade_wz(&up, &wz),
            [
                "`CloseReason::MaxSessions` is 6 and upstream's MAX_SESSIONS is 3: the byte wz writes is not the reason upstream reads",
                "`CloseReason::Unresponsive` is 3 and upstream's UNRESPONSIVE is 6: the byte wz writes is not the reason upstream reads",
            ]
        );
        assert_eq!(camel("CONNECTION_TO_SELF"), "ConnectionToSelf");
    }
}
