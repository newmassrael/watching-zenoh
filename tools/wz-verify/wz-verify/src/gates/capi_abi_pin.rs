// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `capi-abi-pin`: the dissect ABI's symbol set is pinned to its revision number, each symbol to
//! the revision that brought it.
//!
//! `scripts/run-ci.sh` runs this gate (`--selftest`) as `scripts/wz-verify.sh capi_abi_pin`, in
//! place of its script's pure modes. The driver with no argument reads the built cdylib, so it
//! stays with the script, which also holds the pinned table this port reads.
//!
//! The port of the static modes of `scripts/lib/capi_abi_pin.py`, whose docstring states the
//! contract and why both halves are read from the artifact. `--selftest` (the header reader, the
//! drift and table findings, and the script's own table) and `--history` (the table by revision)
//! print what the script prints.
//!
//! Deliberate differences:
//!
//! 1. The script with no argument is a driver: it reads the release cdylib with `nm` and loads it
//!    through `ctypes` to ask its revision and record layout, which belongs to the lane that built
//!    it. The port ends there with one line naming the script on stderr, exit 2.
//! 2. The pinned table (`EXPECTED_VERSION`, `EXPECTED_SYMBOLS`) is the script's own data, so the
//!    port reads it from the script's syntax (`wz_corpus::pyparse`) rather than holding a copy that
//!    could drift from it. A script whose table cannot be read is refused with
//!    `capi-abi-pin: FAIL -- <why>` on stderr, exit 1.
//! 3. A selftest case that fails names its values in Python's `repr` for a text, a list and a
//!    table; the script prints a `set` of symbols as the sorted list it builds, and so does this.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::ast::{C, K};
use wz_corpus::py::py_repr_str;
use wz_corpus::pyparse;
use wz_corpus::pyre::{self, Re};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/lib/capi_abi_pin.py"],
    env: &[],
    outside: &[],
};

/// The script whose table this port reads.
const SCRIPT: &str = "scripts/lib/capi_abi_pin.py";

static DEFINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^#define\s+WZ_DISSECT_ABI_REVISION\s+(-?\d+)\s*$", pyre::M));

/// `WZ_DISSECT_ABI_REVISION` as the C preprocessor would see it, or none.
fn header_revision(text: &str) -> Option<i64> {
    DEFINE.search(text).and_then(|m| m.g(1).parse().ok())
}

/// The pinned table: symbol to the revision that first exported it.
type Pinned = BTreeMap<String, i64>;

/// What is wrong with the table itself, with no artifact to read.
fn pin_findings(pinned: &Pinned, pinned_version: i64) -> Vec<String> {
    let mut findings = Vec::new();
    for (name, since) in pinned {
        if *since > pinned_version {
            findings.push(format!(
                "{name} is pinned since ABI {since}, after the pinned revision {pinned_version}"
            ));
        } else if *since < 1 {
            findings.push(format!(
                "{name} is pinned since ABI {since}; revisions start at 1"
            ));
        }
    }
    findings
}

/// Each symbol the artifact and the pin disagree about, with its revision.
fn drift_findings(
    symbols: &BTreeSet<String>,
    version: i64,
    pinned: &Pinned,
    pinned_version: i64,
) -> Vec<String> {
    let new_at = if version > pinned_version {
        version
    } else {
        pinned_version + 1
    };
    let mut lines: Vec<String> = symbols
        .iter()
        .filter(|name| !pinned.contains_key(*name))
        .map(|name| format!("exported but not pinned: {name} -- pin it as \"{name}\": {new_at}"))
        .collect();
    for (name, since) in pinned {
        if !symbols.contains(name) {
            lines.push(format!(
                "pinned but not exported: {name} (since ABI {since})"
            ));
        }
    }
    lines
}

/// The table a consumer reads: each revision and the symbols it brought.
fn history(pinned: &Pinned) -> String {
    let mut by_revision: BTreeMap<i64, Vec<&str>> = BTreeMap::new();
    for (name, since) in pinned {
        by_revision.entry(*since).or_default().push(name);
    }
    by_revision
        .iter()
        .map(|(since, names)| format!("ABI {since}: {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The script's `EXPECTED_VERSION` and `EXPECTED_SYMBOLS`, from its own syntax.
fn read_table(source: &str) -> Result<(i64, Pinned), String> {
    let tree = pyparse::parse(source).map_err(|e| format!("{SCRIPT} does not parse ({e})"))?;
    let (mut version, mut symbols) = (None, None);
    for &node in tree.body() {
        let (names, value) = match tree.kind(node) {
            K::Assign { targets, value } => (
                targets
                    .iter()
                    .filter_map(|&t| tree.name_id(t))
                    .collect::<Vec<_>>(),
                Some(*value),
            ),
            K::AnnAssign { target, value, .. } => match tree.name_id(*target) {
                Some(name) => (vec![name], *value),
                None => continue,
            },
            _ => continue,
        };
        let Some(value) = value else {
            continue;
        };
        if names.contains(&"EXPECTED_VERSION") {
            match tree.kind(value) {
                K::Constant(C::Int(Some(n))) => {
                    version = Some(
                        i64::try_from(*n)
                            .map_err(|_| "EXPECTED_VERSION is past 64 bits".to_string())?,
                    );
                }
                _ => return Err("EXPECTED_VERSION is not an integer literal".to_string()),
            }
        }
        if names.contains(&"EXPECTED_SYMBOLS") {
            let K::Dict { keys, values } = tree.kind(value) else {
                return Err("EXPECTED_SYMBOLS is not a dict literal".to_string());
            };
            let mut table = Pinned::new();
            for (key, value) in keys.iter().zip(values) {
                let name = key.and_then(|k| tree.const_str(k));
                let since = match tree.kind(*value) {
                    K::Constant(C::Int(Some(n))) => i64::try_from(*n).ok(),
                    _ => None,
                };
                let (Some(name), Some(since)) = (name, since) else {
                    return Err(
                        "EXPECTED_SYMBOLS holds an entry that is not a string and an integer"
                            .to_string(),
                    );
                };
                table.insert(name.to_string(), since);
            }
            symbols = Some(table);
        }
    }
    match (version, symbols) {
        (Some(version), Some(symbols)) => Ok((version, symbols)),
        _ => Err(format!(
            "{SCRIPT} assigns no EXPECTED_VERSION or no EXPECTED_SYMBOLS at module level"
        )),
    }
}

fn read_script(cx: &Context) -> Result<(i64, Pinned), String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    match corpus.text(SCRIPT) {
        Ok(Some(source)) => read_table(source),
        Ok(None) => Err(format!("{SCRIPT}: not a file of the tree")),
        Err(e) => Err(format!("{SCRIPT}: {e}")),
    }
}

/// `repr` of a list of texts.
fn list_repr<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
    let parts: Vec<String> = items.into_iter().map(|s| py_repr_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

/// `repr` of a table.
fn table_repr(table: &[(&str, i64)]) -> String {
    let parts: Vec<String> = table
        .iter()
        .map(|(k, v)| format!("{}: {v}", py_repr_str(k)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

fn pinned_of(rows: &[(&str, i64)]) -> Pinned {
    rows.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn symbols_of(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_string()).collect()
}

/// The fixtures, in the script's order; the first that fails is the message.
fn fixture_failure() -> Option<String> {
    let cases: [(&str, Option<i64>); 4] = [
        ("#define WZ_DISSECT_ABI_REVISION 7\n", Some(7)),
        (
            " * compare it against WZ_DISSECT_ABI_REVISION 3 before reading\n",
            None,
        ),
        ("/* no revision here */\n", None),
        (
            " * WZ_DISSECT_ABI_REVISION 4\n#define WZ_DISSECT_ABI_REVISION 9\n",
            Some(9),
        ),
    ];
    let shown = |v: Option<i64>| v.map_or("None".to_string(), |n| n.to_string());
    for (text, want) in cases {
        let got = header_revision(text);
        if got != want {
            return Some(format!(
                "{} read as {}, expected {}",
                py_repr_str(text),
                shown(got),
                shown(want)
            ));
        }
    }
    let pinned = pinned_of(&[("wz_a", 1), ("wz_b", 3)]);
    let drift_cases: [(&[&str], i64, &[&str]); 4] = [
        (&["wz_a", "wz_b"], 3, &[]),
        (
            &["wz_a", "wz_b", "wz_c"],
            4,
            &["exported but not pinned: wz_c -- pin it as \"wz_c\": 4"],
        ),
        (
            &["wz_a", "wz_b", "wz_c"],
            3,
            &["exported but not pinned: wz_c -- pin it as \"wz_c\": 4"],
        ),
        (
            &["wz_a"],
            3,
            &["pinned but not exported: wz_b (since ABI 3)"],
        ),
    ];
    for (names, version, want) in drift_cases {
        let symbols = symbols_of(names);
        let got = drift_findings(&symbols, version, &pinned, 3);
        if got != want {
            let want: Vec<String> = want.iter().map(|w| (*w).to_string()).collect();
            return Some(format!(
                "symbols {} at ABI {version} gave {}, expected {}",
                list_repr(&symbols),
                list_repr(&got),
                list_repr(&want)
            ));
        }
    }
    /// A pinned table, the ABI version it is judged at and the findings it must earn.
    type TableCase<'a> = (&'a [(&'a str, i64)], i64, usize);
    let table_cases: [TableCase<'_>; 3] = [
        (&[("wz_a", 1), ("wz_b", 3)], 3, 0),
        (&[("wz_a", 1), ("wz_b", 4)], 3, 1),
        (&[("wz_a", 0)], 3, 1),
    ];
    for (table, version, want) in table_cases {
        let got = pin_findings(&pinned_of(table), version).len();
        if got != want {
            return Some(format!(
                "table {} at ABI {version} gave {got} finding(s), expected {want}",
                table_repr(table)
            ));
        }
    }
    let table = pinned_of(&[("wz_b", 3), ("wz_a", 1), ("wz_c", 3)]);
    if history(&table) != "ABI 1: wz_a\nABI 3: wz_b, wz_c" {
        return Some("the history table".to_string());
    }
    None
}

fn selftest_over(version: i64, symbols: &Pinned) -> Report {
    if let Some(failure) = fixture_failure() {
        return Report::refused(format!("capi-abi-pin: selftest FAIL -- {failure}"));
    }
    let own = pin_findings(symbols, version);
    if !own.is_empty() {
        return Report::refused(format!(
            "capi-abi-pin: selftest FAIL -- this file's own table:\n  {}",
            own.join("\n  ")
        ));
    }
    let mut report = Report::default();
    report.out("capi-abi-pin: selftest OK");
    report
}

pub struct CapiAbiPin;

pub const GATE: &dyn Gate = &CapiAbiPin;

impl Gate for CapiAbiPin {
    fn origin(&self) -> Origin {
        Origin::Script(SCRIPT)
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script's own check reads the built library (difference 1); what the port holds of the
    /// tree is its selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        match read_script(cx) {
            Ok((version, symbols)) => selftest_over(version, &symbols),
            Err(e) => Report::refused(format!("capi-abi-pin: FAIL -- {e}")),
        }
    }

    /// The script's own argv reading: `--selftest`, `--history`, or nothing.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--selftest" => self.selftest(cx),
            [mode] if mode == "--history" => match read_script(cx) {
                Ok((_, symbols)) => {
                    let mut report = Report::default();
                    report.out(history(&symbols));
                    report
                }
                Err(e) => Report::refused(format!("capi-abi-pin: FAIL -- {e}")),
            },
            [] => {
                let mut report = Report::refused(
                    "capi_abi_pin.py: with no argument it reads the built cdylib with nm and \
                     ctypes, which is the script's; this port reads only the tree",
                );
                report.code = 2;
                report
            }
            _ => {
                let mut report = Report::refused("usage: capi_abi_pin.py [--selftest | --history]");
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "capi_abi_pin");
    }

    const SCRIPT_FIXTURE: &str = "EXPECTED_VERSION = 4\nEXPECTED_LAYOUT = (1, 2)\n\
        EXPECTED_SYMBOLS: dict[str, int] = {\n    \"wz_dissect_b\": 3,\n    # a note\n    \
        \"wz_dissect_a\": 1,\n    \"wz_dissect_c\": 3,\n}\n";

    #[test]
    fn capi_abi_pin_fixtures_hold() {
        assert_eq!(fixture_failure(), None);
    }

    #[test]
    fn capi_abi_pin_reads_its_table_from_the_script() {
        let (version, symbols) = read_table(SCRIPT_FIXTURE).unwrap();
        assert_eq!(version, 4);
        assert_eq!(
            history(&symbols),
            "ABI 1: wz_dissect_a\nABI 3: wz_dissect_b, wz_dissect_c"
        );
        let report = selftest_over(version, &symbols);
        assert_eq!(report.stdout, "capi-abi-pin: selftest OK\n");
        assert_eq!(report.code, 0);
    }

    #[test]
    fn capi_abi_pin_refuses_a_table_that_cannot_be_true() {
        let (_, symbols) = read_table(SCRIPT_FIXTURE).unwrap();
        let report = selftest_over(2, &symbols);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "capi-abi-pin: selftest FAIL -- this file's own table:\n  wz_dissect_b is pinned \
             since ABI 3, after the pinned revision 2\n  wz_dissect_c is pinned since ABI 3, \
             after the pinned revision 2\n"
        );
        assert!(read_table("EXPECTED_VERSION = 4\n").is_err());
        assert!(read_table("EXPECTED_VERSION = 4\nEXPECTED_SYMBOLS = {\"a\": \"1\"}\n").is_err());
    }

    #[test]
    fn capi_abi_pin_names_its_usage_and_refuses_the_artifact_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: capi_abi_pin.py [--selftest | --history]\n"
        );
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .starts_with("capi_abi_pin.py: with no argument"));
    }
}
