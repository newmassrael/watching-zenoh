// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `retired-script`: the script of a wired gate keeps no rule of its own.
//!
//! A gate wired to its port (PORTING.md, "Wiring a ported gate") is run by every hook and lane
//! as `scripts/wz-verify.sh <module>`; its script stays only while other modules import it. A
//! change made to such a script reaches no verdict: the lanes that classified a new manifest
//! feature in `zenoh_c_archive_arm.py`, moved the legs `nondefault_feature_legs_gate.py`
//! reads, or changed how `lane_reach_gate.py` reads Layer E's sweep each left the port, the
//! gate that runs, judging by the rule before them, and main went red on every one.
//!
//! # The rule
//!
//! Every script a wired gate still names is a row of [`REGISTER`]: the script, the module-level
//! names whose assignments are data its port reads from the script's own syntax (`-` for none),
//! and the SHA-256 of the script's text with those assignments taken out. A table lanes add to is
//! kept in one place: either in the port, or in such an assignment, which the port and the
//! script's importers read alike; an edit of it moves no digest. The script's
//! `if __name__ == "__main__":` block is taken out too: no importer runs it and the port reads none
//! of it, so an edit of every script's entry at once, which carries no rule, asks for no digest.
//! Any other change to the script
//! moves the digest and is a finding, which names the port to change instead. A change the
//! importers need writes the digest the finding prints into the row, in the same commit.
//!
//! The text taken out of a declared assignment or of the block is its lines, from the comment lines
//! directly above it to its last line; the digest is of the remaining lines joined by `\n`. A declared name
//! that is no module-level assignment of the script, or that its port's file does not name as a
//! string, is a finding: data no reader reads would hold a table in two places again. A row for
//! a script no wired gate names, a second row, a script with no row and an empty population are
//! findings too.

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::ast::{Id, Tree, K};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::python_selftest_layer_gate::is_main_guard;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/lib", "tools/wz-verify/wz-verify/src/gates"],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures, and nothing of the tree.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The register of the scripts wired gates keep, from the root. It is beside them and not in this tool's
/// directory: the tool's binary is keyed by all that directory holds, and no build reads this.
pub const REGISTER: &str = "scripts/lib/retired-scripts.tsv";
const HEADER: [&str; 3] = ["script", "data", "digest"];
const PORTS: &str = "tools/wz-verify/wz-verify/src/gates";

/// The value of the last module-level assignment of `name` in `tree` (`NAME = ..` or
/// `NAME: T = ..`), which a port reads a table from.
pub fn assigned(tree: &Tree, name: &str) -> Option<Id> {
    let mut found = None;
    for &node in tree.body() {
        match tree.kind(node) {
            K::Assign { targets, value }
                if targets.iter().any(|&t| tree.name_id(t) == Some(name)) =>
            {
                found = Some(*value);
            }
            K::AnnAssign {
                target,
                value: Some(value),
                ..
            } if tree.name_id(*target) == Some(name) => {
                found = Some(*value);
            }
            _ => {}
        }
    }
    found
}

/// The strings of a set, tuple or list literal, or of `frozenset(..)`/`set(..)`/`tuple(..)` of
/// one; none when an item is no string literal.
pub fn string_items(tree: &Tree, value: Id) -> Option<Vec<String>> {
    let items = match tree.kind(value) {
        K::Set(elts) | K::Tuple { elts, .. } | K::List { elts, .. } => elts,
        K::Call {
            func,
            args,
            keywords,
        } if keywords.is_empty()
            && args.len() == 1
            && matches!(tree.name_id(*func), Some("frozenset" | "set" | "tuple")) =>
        {
            return string_items(tree, args[0]);
        }
        _ => return None,
    };
    items
        .iter()
        .map(|&item| tree.const_str(item).map(str::to_string))
        .collect()
}

/// The script's text with the assignments of `data` and its `__main__` block taken out, each from
/// the comment lines directly above it; an error names a declared name the script does not assign.
pub fn masked(source: &str, data: &[String]) -> Result<String, String> {
    let tree = pyparse::parse(source).map_err(|e| format!("does not parse ({e})"))?;
    let lines: Vec<&str> = source.split('\n').collect();
    let mut dropped = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for &node in tree.body() {
        let names: Vec<&str> = match tree.kind(node) {
            K::Assign { targets, .. } => targets.iter().filter_map(|&t| tree.name_id(t)).collect(),
            K::AnnAssign { target, .. } => tree.name_id(*target).into_iter().collect(),
            _ => Vec::new(),
        };
        let hit: Vec<&str> = names
            .into_iter()
            .filter(|name| data.iter().any(|d| d == name))
            .collect();
        if hit.is_empty() && !is_main_guard(&tree, node) {
            continue;
        }
        let Some(span) = tree.span(node) else {
            continue;
        };
        seen.extend(hit);
        let mut start = span.line as usize;
        while start > 1 && lines[start - 2].trim_start().starts_with('#') {
            start -= 1;
        }
        dropped.extend(start..=span.end_line as usize);
    }
    let missing: Vec<&str> = data
        .iter()
        .map(String::as_str)
        .filter(|name| !seen.contains(name))
        .collect();
    if !missing.is_empty() {
        return Err(format!("assigns no {} at module level", missing.join(", ")));
    }
    Ok(lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !dropped.contains(&(i + 1)))
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// The digest a row holds of `source`, over its text as [`masked`] leaves it.
pub fn digest(source: &str, data: &[String]) -> Result<String, String> {
    masked(source, data).map(|text| py::sha256_hex(text.as_bytes()))
}

/// One row of the register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub data: Vec<String>,
    pub digest: String,
}

/// The register's rows by script; a line that does not read as a row is a finding.
pub fn rows(text: &str, findings: &mut Vec<String>) -> BTreeMap<String, Row> {
    let mut out = BTreeMap::new();
    let mut header = false;
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if !header {
            if cells != HEADER {
                findings.push(format!(
                    "{REGISTER}: the header is {cells:?}, not {HEADER:?}"
                ));
            }
            header = true;
            continue;
        }
        let [script, data, sum] = cells.as_slice() else {
            findings.push(format!(
                "{REGISTER}: a line of {} cell(s): {line}",
                cells.len()
            ));
            continue;
        };
        let data: Vec<String> = if *data == "-" {
            Vec::new()
        } else {
            data.split(',').map(str::to_string).collect()
        };
        let row = Row {
            data,
            digest: sum.to_string(),
        };
        if out.insert(script.to_string(), row).is_some() {
            findings.push(format!("{REGISTER}: {script} has a second row"));
        }
    }
    if !header {
        findings.push(format!("{REGISTER}: no header and no row"));
    }
    out
}

/// The scripts wired gates keep, each with its port's file, from the root.
pub fn population() -> Vec<(String, String)> {
    crate::gates::ALL
        .iter()
        .filter(|gate| gate.wired())
        .filter_map(|gate| match gate.origin() {
            Origin::Script(script) => {
                Some((script.to_string(), format!("{PORTS}/{}.rs", gate.name())))
            }
            Origin::Retired(_) => None,
        })
        .collect()
}

/// The rule over `corpus` and `population` (script, port): what is held, and the findings.
pub fn judge(corpus: &Corpus, population: &[(String, String)]) -> (String, Vec<String>) {
    let mut findings = Vec::new();
    if population.is_empty() {
        findings.push("no wired gate keeps its script, so this gate held nothing".to_string());
        return (String::new(), findings);
    }
    let register = match corpus.text(REGISTER) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => {
            findings.push(format!("{REGISTER} is missing, so no kept script is held"));
            return (String::new(), findings);
        }
        Err(e) => {
            findings.push(format!("{REGISTER}: {e}"));
            return (String::new(), findings);
        }
    };
    let table = rows(&register, &mut findings);
    let kept: BTreeSet<&str> = population
        .iter()
        .map(|(script, _)| script.as_str())
        .collect();
    for script in table.keys().filter(|s| !kept.contains(s.as_str())) {
        findings.push(format!(
            "{REGISTER}: a row for {script}, which no wired gate keeps: take the row out"
        ));
    }
    let mut declaring = 0;
    for (script, port) in population {
        let Some(row) = table.get(script) else {
            findings.push(format!(
                "{script} is kept by a wired gate and has no row of {REGISTER}: add it, with the \
                 names its port reads from it and the digest this gate prints for it"
            ));
            continue;
        };
        let source = match corpus.text(script) {
            Ok(Some(text)) => text,
            Ok(None) => {
                findings.push(format!(
                    "{script}: the script a wired gate keeps is missing"
                ));
                continue;
            }
            Err(e) => {
                findings.push(format!("{script}: {e}"));
                continue;
            }
        };
        if !row.data.is_empty() {
            declaring += 1;
            let port_text = corpus.text(port).ok().flatten().unwrap_or_default();
            for name in &row.data {
                if !port_text.contains(&format!("\"{name}\"")) {
                    findings.push(format!(
                        "{script}: {name} is declared data, and {port} does not read it: a \
                         table its port does not read is a second table"
                    ));
                }
            }
        }
        match digest(source, &row.data) {
            Err(why) => findings.push(format!("{script}: {why}")),
            Ok(got) if got != row.digest => findings.push(format!(
                "{script} changed outside its data ({}): its gate is {port}, which reads none of \
                 this script's code. Make the change in the port. If a module that imports the \
                 script needs it, write {got} as its digest in {REGISTER} in the same commit",
                if row.data.is_empty() {
                    "none".to_string()
                } else {
                    row.data.join(", ")
                }
            )),
            Ok(_) => {}
        }
    }
    let held = format!(
        "retired-script: {} script(s) kept for their importers, {declaring} declaring data their \
         port reads, each held to its digest",
        population.len()
    );
    (held, findings)
}

fn report(held: String, findings: Vec<String>) -> Report {
    let mut report = Report::default();
    if findings.is_empty() {
        report.out(held);
        return report;
    }
    report.err("retired-script: FAIL");
    for finding in findings {
        report.err(format!("  - {finding}"));
    }
    report.code = 1;
    report
}

const SCRIPT: &str = "scripts/lib/kept.py";
const PORT: &str = "tools/wz-verify/wz-verify/src/gates/kept.rs";
const KEPT: &str = "import os\n\n# the table\n# of two\nTABLE = frozenset({\n    # a row\n    \"a\",\n})\n\n\ndef f():\n    return TABLE\n";

fn fixture(script: &str, register_data: &str, register_digest: &str, port: &str) -> Corpus {
    let register =
        format!("# kept\nscript\tdata\tdigest\n{SCRIPT}\t{register_data}\t{register_digest}\n");
    Corpus::in_memory([
        (SCRIPT.to_string(), script.to_string()),
        (REGISTER.to_string(), register),
        (PORT.to_string(), port.to_string()),
    ])
}

/// Each arm of the rule over fixtures: `(label, held)`.
pub fn arms() -> Vec<(&'static str, bool)> {
    let population = vec![(SCRIPT.to_string(), PORT.to_string())];
    let data = vec!["TABLE".to_string()];
    let good = digest(KEPT, &data).unwrap_or_default();
    let reads = "assigned(&tree, \"TABLE\")";
    let verdict = |corpus: Corpus| judge(&corpus, &population).1;
    let edited_data = KEPT
        .replace("    \"a\",\n", "    \"a\",\n    \"b\",\n")
        .replace("# of two", "# of three");
    let edited_code = KEPT.replace("return TABLE", "return sorted(TABLE)");
    let entered = format!("{KEPT}\n\nif __name__ == \"__main__\":\n    f()\n");
    let entry = digest(&entered, &data).unwrap_or_default();
    let edited_entry = entered.replace(
        "    f()\n",
        "    import limits\n\n    limits.hold()\n    f()\n",
    );
    let edited_both = edited_entry.replace("return TABLE", "return sorted(TABLE)");
    let bare = digest(KEPT, &[]).unwrap_or_default();
    vec![
        ("the register's row holds the script", verdict(fixture(KEPT, "TABLE", &good, reads)).is_empty()),
        ("a row and a comment added to the data move nothing", verdict(fixture(&edited_data, "TABLE", &good, reads)).is_empty()),
        ("a change to the code is a finding", verdict(fixture(&edited_code, "TABLE", &good, reads)).iter().any(|f| f.contains("changed outside its data (TABLE)"))),
        ("a change to the __main__ block moves nothing", verdict(fixture(&edited_entry, "TABLE", &entry, reads)).is_empty()),
        ("a change to the code beside the block is a finding", verdict(fixture(&edited_both, "TABLE", &entry, reads)).iter().any(|f| f.contains("changed outside its data (TABLE)"))),
        ("with no data declared, a change to the table is a finding too", verdict(fixture(&edited_data, "-", &bare, reads)).len() == 1),
        ("data the port does not read is a finding", verdict(fixture(KEPT, "TABLE", &good, "")).iter().any(|f| f.contains("does not read it"))),
        ("data the script does not assign is a finding", verdict(fixture(KEPT, "TABLE,OTHER", &good, "\"TABLE\" \"OTHER\"")).iter().any(|f| f.contains("assigns no OTHER"))),
        ("a kept script with no row is a finding", judge(&fixture(KEPT, "TABLE", &good, reads), &[(SCRIPT.to_string(), PORT.to_string()), ("scripts/lib/other.py".to_string(), PORT.to_string())]).1.iter().any(|f| f.contains("other.py is kept by a wired gate and has no row"))),
        ("a row no wired gate keeps is a finding", verdict(Corpus::in_memory([(SCRIPT.to_string(), KEPT.to_string()), (REGISTER.to_string(), format!("script\tdata\tdigest\n{SCRIPT}\tTABLE\t{good}\nscripts/lib/gone.py\t-\tx\n")), (PORT.to_string(), reads.to_string())])).iter().any(|f| f.contains("gone.py, which no wired gate keeps"))),
        ("an empty population is refused", !judge(&fixture(KEPT, "TABLE", &good, reads), &[]).1.is_empty()),
    ]
}

/// The gate.
pub struct RetiredScript;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RetiredScript;

impl Gate for RetiredScript {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify retired_script_gate")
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

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => {
                let (held, findings) = judge(corpus, &population());
                report(held, findings)
            }
            Err(e) => Report::refused(format!("retired-script: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let arms = arms();
        let mut report = Report::default();
        for (label, held) in &arms {
            if !held {
                report.err(format!("  retired-script selftest FAIL: {label}"));
                report.code = 1;
            }
        }
        report.out(format!(
            "retired-script selftest: {}/{} arm(s) pass",
            arms.iter().filter(|(_, held)| *held).count(),
            arms.len()
        ));
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_script_gate_holds_every_arm() {
        for (label, held) in arms() {
            // Red if an arm of the rule stops holding: the label names which.
            assert!(held, "{label}");
        }
    }

    #[test]
    fn retired_script_gate_masks_a_declared_assignment_with_its_comments() {
        let data = vec!["TABLE".to_string()];
        // Red if the comment lines above a table, or its rows, stay in the digested text.
        assert_eq!(
            masked(KEPT, &data).unwrap(),
            "import os\n\n\n\ndef f():\n    return TABLE\n"
        );
        assert_eq!(masked(KEPT, &[]).unwrap(), KEPT);
    }

    #[test]
    fn retired_script_gate_masks_the_main_block_with_its_comments() {
        let source = "def f():\n    pass\n\n\n# the entry\nif __name__ == \"__main__\":\n    f()\n";
        // Red if a line of the block, or its comment, stays in the digested text.
        assert_eq!(masked(source, &[]).unwrap(), "def f():\n    pass\n\n\n");
        let other = source.replace("__main__", "__mp_main__");
        // Red if any `if` at module level is taken for the entry.
        assert_eq!(masked(&other, &[]).unwrap(), other);
    }

    #[test]
    fn retired_script_gate_reads_a_table_of_strings() {
        let tree = pyparse::parse(KEPT).unwrap();
        let value = assigned(&tree, "TABLE").unwrap();
        // Red if a frozenset of string literals is not read as its strings.
        assert_eq!(string_items(&tree, value).unwrap(), ["a"]);
        let tree = pyparse::parse("T = (\"a\", f())\n").unwrap();
        assert_eq!(string_items(&tree, assigned(&tree, "T").unwrap()), None);
        assert_eq!(assigned(&tree, "U"), None);
    }

    #[test]
    fn retired_script_gate_reads_a_register_line_by_line() {
        let mut findings = Vec::new();
        let table = rows(
            "script\tdata\tdigest\na.py\tX,Y\td\na.py\t-\te\nb.py\t-\n",
            &mut findings,
        );
        // Red if a second row or a short line is dropped rather than found.
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert_eq!(table["a.py"].data, Vec::<String>::new());
    }

    #[test]
    fn retired_script_gate_names_a_kept_script_of_this_registry() {
        // Red if the population is not read from the registry: the archive arm keeps its script.
        assert!(population().iter().any(|(script, port)| script
            == "scripts/lib/zenoh_c_archive_arm.py"
            && port.ends_with("/zenoh_c_archive_arm.rs")));
        assert_eq!(GATE.name(), "retired_script_gate");
    }
}
