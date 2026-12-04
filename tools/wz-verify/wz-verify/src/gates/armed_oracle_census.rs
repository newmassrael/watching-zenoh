// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `armed-oracle`: every adjudicator `run-ci.sh` arms names what a machine must already have,
//! and `--probe` asks a machine whether it has it.
//!
//! The port of `scripts/lib/armed_oracle_census.py`, whose docstring states the rule, the
//! population and the closed set of oracle kinds. `--check` reads `scripts/run-ci.sh`,
//! `.github/workflows/ci.yml` and the rows' test sources through the corpus. `--probe` and
//! the selftest's presence test run the script's one shell command per oracle (`bash -c`, or
//! `ssh` with `--host`): asking a machine is that mode's whole work.
//!
//! Differences:
//! 1. A file the script cannot read is named with the error Python's `open` gives a missing
//!    file (`[Errno 2] No such file or directory: '<path>'`), the path under the corpus's root;
//!    a file the corpus has that is not UTF-8 is read with its invalid bytes replaced, where the
//!    script stops on a `UnicodeDecodeError`.
//! 2. A row's test is located among the corpus's files (`pylib::test_sources`, difference 1).

use std::collections::BTreeSet;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Report};
use crate::pylib::test_sources;
use crate::text::{py_str_list, py_tuple};

const RUN_CI: &str = "scripts/run-ci.sh";
const TESTS: &str = "crates/wz-integration-tests/tests";
const CI_YML: &str = ".github/workflows/ci.yml";

/// An arming: the env prefix on a `cargo test`.
static ARMING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+cargo\b",
        pyre::NONE,
    )
});

/// Every occurrence of the same assignment, armings included.
static ANY_ASSIGN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+(\S+)", pyre::NONE));

/// A nested-lane arming: the flag prefixed on a run of another layer of this script.
static NESTED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+bash\s+scripts/run-ci\.sh\s+--layer\s+([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});

/// An oracle: its kind and its name.
type Oracle = (&'static str, &'static str);

/// `flag -> (test file, oracles)`.
#[derive(Clone, Copy)]
struct Row {
    flag: &'static str,
    test: &'static str,
    oracles: &'static [Oracle],
}

const ROWS: &[Row] = &[
    Row {
        flag: "WZ_TCPDUMP_REQUIRE",
        test: "bsd_af_tcpdump_adjudicator.rs",
        oracles: &[("program", "tcpdump")],
    },
    Row {
        flag: "WZ_DLT_HEADER_REQUIRE",
        test: "pcap_dlt_header_adjudicator.rs",
        oracles: &[("file", "/usr/include/pcap/dlt.h")],
    },
    Row {
        flag: "WZ_PROTO_REGISTRY_REQUIRE",
        test: "ip_protocol_opinion_split.rs",
        oracles: &[("file", "/etc/protocols"), ("program", "tcpdump")],
    },
    Row {
        flag: "WZ_PROTOC_REQUIRE",
        test: "proto_door_protoc_oracle.rs",
        oracles: &[
            ("program", "protoc"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ],
    },
    Row {
        flag: "WZ_DEPLOY_REPORT_REQUIRE",
        test: "wz-session-core/tests/it/files/session_slot_pool_deploy.rs",
        oracles: &[("program", "python3"), ("python-module", "yaml")],
    },
    Row {
        flag: "WZ_NANOPB_REFERENCE_REQUIRE",
        test: "wz-capture/src/proto_nanopb_tests.rs",
        oracles: &[
            ("program", "python3"),
            ("python-module", "ensurepip"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ],
    },
    Row {
        flag: "WZ_PICO_FORMS_REQUIRE",
        test: "wz-integration-tests/tests/it/files/pico_additional_split_wire.rs",
        oracles: &[("program", "cc")],
    },
];

const KINDS: [&str; 3] = ["file", "program", "python-module"];

/// The Debian package that provides each `file` and `python-module` oracle.
const PROVIDED_BY: &[(Oracle, &str)] = &[
    (("file", "/usr/include/pcap/dlt.h"), "libpcap-dev"),
    (("file", "/etc/protocols"), "netbase"),
    (
        ("file", "/usr/include/google/protobuf/descriptor.proto"),
        "libprotobuf-dev",
    ),
    (("python-module", "yaml"), "python3-yaml"),
    (("python-module", "ensurepip"), "python3-venv"),
];

/// The tables a check reads; the selftest swaps them.
struct Tables<'a> {
    rows: &'a [Row],
    provided: &'a [(Oracle, &'static str)],
}

const REAL: Tables<'static> = Tables {
    rows: ROWS,
    provided: PROVIDED_BY,
};

impl Tables<'_> {
    /// The rows sorted by flag (`sorted(ROWS.items())`).
    fn sorted_rows(&self) -> Vec<Row> {
        let mut rows = self.rows.to_vec();
        rows.sort_by_key(|row| row.flag);
        rows
    }

    fn row(&self, flag: &str) -> Option<&Row> {
        self.rows.iter().find(|row| row.flag == flag)
    }

    fn provides(&self, oracle: Oracle) -> Option<&'static str> {
        self.provided
            .iter()
            .find(|(key, _)| *key == oracle)
            .map(|(_, package)| *package)
    }
}

/// What a machine is asked for so a lane arming `flag` can run there: the commands its
/// `program` oracles name, and the packages that provide its `file` and `python-module` ones.
fn requirements(tables: &Tables, flag: &str) -> (Vec<String>, Vec<String>) {
    let row = tables.row(flag).expect("a flag with a row");
    let commands = row
        .oracles
        .iter()
        .filter(|(kind, _)| *kind == "program")
        .map(|(_, name)| name.to_string())
        .collect();
    let packages = row
        .oracles
        .iter()
        .filter(|(kind, _)| *kind != "program")
        .map(|oracle| tables.provides(*oracle).expect("a provider").to_string())
        .collect();
    (commands, packages)
}

/// A row's test file: a bare name is in `wz-integration-tests/tests`, in either layout.
fn test_path(corpus: &Corpus, test: &str) -> String {
    if test.contains('/') {
        return format!("crates/{test}");
    }
    test_sources::locate(corpus, TESTS, test_sources::stem(test))
        .unwrap_or_else(|| format!("{TESTS}/{test}"))
}

fn armings(text: &str) -> BTreeSet<String> {
    ARMING.findall(text).into_iter().collect()
}

/// Assignments that are neither an arming nor prose about one, decided by where they sit.
fn unclassifiable(text: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    for (number, line) in text.split('\n').enumerate() {
        let nested: BTreeSet<usize> = NESTED.finditer(line).iter().map(|m| m.start()).collect();
        for m in ANY_ASSIGN.finditer(line) {
            if m.g(2).starts_with("cargo") || nested.contains(&m.start()) {
                continue;
            }
            if py::lstrip(line).starts_with('#') || line[..m.start()].contains("echo ") {
                continue;
            }
            out.push((number + 1, m.g(1).to_string(), m.g(2).to_string()));
        }
    }
    out
}

/// `(line, flag, layer)` for every nested-lane arming outside a comment.
fn nested_armings(text: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    for (number, line) in text.split('\n').enumerate() {
        if py::lstrip(line).starts_with('#') {
            continue;
        }
        for m in NESTED.finditer(line) {
            if line[..m.start()].contains("echo ") {
                continue;
            }
            out.push((number + 1, m.g(1).to_string(), m.g(2).to_string()));
        }
    }
    out
}

/// What a nested-lane arming owes: the hosted statement, no row, a real layer.
fn nested_findings(tables: &Tables, text: &str, ci_text: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for (number, flag, layer) in nested_armings(text) {
        if tables.row(&flag).is_some() {
            findings.push(format!(
                "run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, and \
                 `{flag}` has a row of machine oracles here. The fleet plan reads those \
                 only from the `cargo` shape, so this lane would be placed on a machine \
                 nobody asked for them; arm it on the `cargo` call instead."
            ));
        }
        let stated = Re::new(&format!(r#"^\s*{flag}:\s*["']?1["']?\s*$"#), pyre::M);
        if stated.search(ci_text).is_none() {
            findings.push(format!(
                "run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, and no \
                 `env:` block of ci.yml arms `{flag}`. A nested arming is accepted as the \
                 statement a hosted job already makes for the whole job; with no such job \
                 it is a new demand on the machine that no row states."
            ));
        }
        let registered = Re::new(
            &format!(r"^\s*run_layer\s+{}\s", pyre::escape(&layer)),
            pyre::M,
        );
        if registered.search(text).is_none() {
            findings.push(format!(
                "run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, which \
                 run-ci.sh does not register with `run_layer`; the inner run selects nothing."
            ));
        }
    }
    findings
}

/// The single-quoting `shlex.quote` does.
fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    let safe = s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c));
    if safe {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn probe_command(kind: &str, name: &str) -> String {
    match kind {
        "file" => format!("test -r {}", shlex_quote(name)),
        "python-module" => format!(
            "python3 -c {} >/dev/null 2>&1",
            shlex_quote(&format!("import {name}"))
        ),
        _ => format!("command -v {} >/dev/null 2>&1", shlex_quote(name)),
    }
}

/// The path a message names a file of the tree by: under the corpus's root.
fn shown(corpus: &Corpus, rel: &str) -> String {
    match corpus.root() {
        Some(root) => root.join(rel).display().to_string(),
        None => rel.to_string(),
    }
}

/// The text of a file of the tree, or the error Python's `open` gives a missing one.
fn read(corpus: &Corpus, rel: &str) -> Result<String, String> {
    match corpus.text(rel) {
        Ok(Some(text)) => Ok(text.to_string()),
        Ok(None) => Err(format!(
            "[Errno 2] No such file or directory: {}",
            py::py_repr_str(&shown(corpus, rel))
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// `check` over the script `text` and the tables, the rest read from the corpus.
fn check_text(corpus: &Corpus, tables: &Tables, text: &str) -> Report {
    let mut report = Report::default();
    let mut findings: Vec<String> = Vec::new();
    let found = armings(text);
    if found.is_empty() {
        report.out(
            "armed-oracle: FAIL -- `run-ci.sh` arms no adjudicator at all. \
             Every assertion below is about a population, and an empty one \
             agrees with everything; if the last arming has genuinely gone, \
             this floor comes down in the same commit that removed it.",
        );
        report.code = 1;
        return report;
    }
    let flags: BTreeSet<String> = tables.rows.iter().map(|row| row.flag.to_string()).collect();
    for flag in found.difference(&flags) {
        findings.push(format!(
            "`run-ci.sh` arms `{flag}` on every runner and no row here says \
             what that runner must already have. An armed flag is a statement \
             about the MACHINE, and item 562 is what an unstated one cost: a \
             whole lane that could not complete anywhere off the hosted job."
        ));
    }
    for flag in flags.difference(&found) {
        findings.push(format!(
            "`{flag}` has a row here and `run-ci.sh` no longer arms it with a \
             `cargo` invocation. Delete the row: a requirement nothing \
             imposes is a demand on every machine for no reason."
        ));
    }
    for (number, flag, next) in unclassifiable(text) {
        findings.push(format!(
            "run-ci.sh:{number}: `{flag}=1` is followed by `{next}` on a line \
             that is neither a comment nor an `echo`, so it is not prose \
             about the flag -- and it does not prefix `cargo`, so this gate \
             cannot read it as an arming either. It will not guess: teach it \
             the shape, or the population it walks is smaller than the \
             file's, which is item 562 arriving again."
        ));
    }
    let ci_text = match read(corpus, CI_YML) {
        Ok(ci_text) => ci_text,
        Err(err) => {
            if !nested_armings(text).is_empty() {
                findings.push(format!(
                    "{} is unreadable ({err}), so no nested arming can be held to it",
                    shown(corpus, CI_YML)
                ));
            }
            String::new()
        }
    };
    findings.extend(nested_findings(tables, text, &ci_text));

    for row in tables.sorted_rows() {
        let (flag, test) = (row.flag, row.test);
        let path = test_path(corpus, test);
        let body = match corpus.text(&path) {
            Ok(Some(body)) => body,
            _ => {
                findings.push(format!(
                    "`{flag}`'s row names `{test}`, which is not a file"
                ));
                continue;
            }
        };
        if !body.contains(flag) {
            findings.push(format!(
                "`{flag}`'s row names `{test}` and that source never mentions \
                 the flag. The row would then describe a test that does not \
                 consult it."
            ));
        }
        if row.oracles.is_empty() {
            findings.push(format!(
                "`{flag}` is armed and its row names no oracle. There is no \
                 'needs nothing' here: a flag that turns a skip into a \
                 failure does so because something has to be present."
            ));
        }
        for &(kind, name) in row.oracles {
            if !KINDS.contains(&kind) {
                findings.push(format!(
                    "`{flag}` declares oracle kind `{kind}`, not in {}",
                    py_tuple(&KINDS)
                ));
                continue;
            }
            if !body.contains(name) {
                findings.push(format!(
                    "`{flag}` declares the {kind} `{name}` and `{test}` does \
                     not name it. The row has drifted from the default the \
                     test actually reaches for, which is the direction that \
                     sends somebody to provision the wrong thing."
                ));
            }
            if kind != "program" && tables.provides((kind, name)).is_none() {
                findings.push(format!(
                    "`{flag}` declares the {kind} `{name}` and PROVIDED_BY names no Debian \
                     package for it, so a fleet unit arming the flag cannot ask a machine \
                     for it and may be placed where it is absent."
                ));
            }
        }
    }

    let named: BTreeSet<Oracle> = tables
        .rows
        .iter()
        .flat_map(|row| row.oracles.iter().copied())
        .collect();
    let provided: BTreeSet<Oracle> = tables.provided.iter().map(|(key, _)| *key).collect();
    for (kind, name) in provided.difference(&named) {
        findings.push(format!(
            "PROVIDED_BY names a package for the {kind} `{name}` and no row's oracle is \
             that {kind}. Delete the entry: it asks every machine for a package nothing needs."
        ));
    }

    if !findings.is_empty() {
        report.out(format!(
            "armed-oracle: FAIL -- {} finding(s)",
            findings.len()
        ));
        for finding in &findings {
            report.out(format!("  {finding}"));
        }
        report.code = 1;
        return report;
    }
    let total: usize = tables.rows.iter().map(|row| row.oracles.len()).sum();
    report.out(format!(
        "  armed-oracle: {} adjudicator(s) armed on every runner by \
         `run-ci.sh`, each naming the test that reads it and the {total} \
         oracle(s) that machine must already have -- every one of them found \
         in that test's own source; {} nested-lane arming(s), \
         each a flag a hosted job arms. `--probe [--host H]` asks a machine.",
        found.len(),
        nested_armings(text).len()
    ));
    report
}

fn check(corpus: &Corpus) -> Report {
    match read(corpus, RUN_CI) {
        Ok(text) => check_text(corpus, &REAL, &text),
        Err(err) => {
            let mut report = Report::default();
            report.out(format!(
                "armed-oracle: FAIL -- {} is unreadable ({err})",
                shown(corpus, RUN_CI)
            ));
            report.code = 1;
            report
        }
    }
}

/// Is this oracle present, here or on `host`? One shell command either way.
fn run_probe(kind: &str, name: &str, host: Option<&str>) -> bool {
    let cmd = probe_command(kind, name);
    let mut command = match host {
        Some(host) => {
            let mut ssh = Command::new("ssh");
            ssh.args(["-o", "ConnectTimeout=10", host, &cmd]);
            ssh
        }
        None => {
            let mut bash = Command::new("bash");
            bash.args(["-c", &cmd]);
            bash
        }
    };
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn probe(tables: &Tables, host: Option<&str>) -> Report {
    let mut report = Report::default();
    if tables.rows.is_empty() {
        report.out(
            "armed-oracle: FAIL -- no row to probe. This mode answers 'can \
             this machine run the armed lanes', and over an empty table the \
             answer is always yes and always worthless.",
        );
        report.code = 1;
        return report;
    }
    let mut missing = Vec::new();
    let mut seen: BTreeSet<Oracle> = BTreeSet::new();
    for row in tables.sorted_rows() {
        for &(kind, name) in row.oracles {
            if !seen.insert((kind, name)) {
                continue;
            }
            let ok = run_probe(kind, name, host);
            report.out(format!(
                "  {:8} {kind:13} {name}",
                if ok { "present" } else { "ABSENT " }
            ));
            if !ok {
                missing.push(format!("{kind} {name} (armed by {})", row.flag));
            }
        }
    }
    let place = host.unwrap_or("this machine");
    if !missing.is_empty() {
        report.out(format!(
            "armed-oracle: {place} is MISSING {} oracle(s), so \
             any lane arming them fails there rather than skipping:",
            missing.len()
        ));
        for line in &missing {
            report.out(format!("  {line}"));
        }
        report.out(
            "  On a Debian-family host: `sudo apt-get install -y libpcap-dev \
             tcpdump netbase python3-yaml` covers the pcap, tcpdump and \
             PyYAML rows this file declares.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  armed-oracle: {place} has every oracle the armed lanes demand"
    ));
    report
}

/// One damage probe of the selftest: its label, the script, the rows and what the refusal says.
struct Case {
    label: &'static str,
    script: &'static str,
    rows: Vec<Row>,
    needle: &'static str,
}

fn real_row(flag: &str) -> Row {
    *REAL.row(flag).expect("a real row")
}

fn cases() -> Vec<Case> {
    let tcpdump = || vec![real_row("WZ_TCPDUMP_REQUIRE")];
    vec![
        Case {
            label: "an arming with no row",
            script: "WZ_NEW_REQUIRE=1 cargo test\nWZ_TCPDUMP_REQUIRE=1 cargo test\n",
            rows: tcpdump(),
            needle: "no row here says",
        },
        Case {
            label: "a row nothing arms",
            script: "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            rows: ROWS.to_vec(),
            needle: "no longer arms it",
        },
        Case {
            label: "an assignment in neither shape",
            script: "WZ_TCPDUMP_REQUIRE=1 cargo test\nWZ_TCPDUMP_REQUIRE=1 bash foo\n",
            rows: tcpdump(),
            needle: "cannot read it as an arming",
        },
        Case {
            label: "an oracle the test does not name",
            script: "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            rows: vec![Row {
                flag: "WZ_TCPDUMP_REQUIRE",
                test: "bsd_af_tcpdump_adjudicator.rs",
                oracles: &[("program", "wireshark")],
            }],
            needle: "does not name it",
        },
        Case {
            label: "a row naming no oracle",
            script: "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            rows: vec![Row {
                flag: "WZ_TCPDUMP_REQUIRE",
                test: "bsd_af_tcpdump_adjudicator.rs",
                oracles: &[],
            }],
            needle: "names no oracle",
        },
        Case {
            label: "a file oracle with no package",
            script: "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            rows: vec![Row {
                flag: "WZ_TCPDUMP_REQUIRE",
                test: "bsd_af_tcpdump_adjudicator.rs",
                oracles: &[
                    ("program", "tcpdump"),
                    ("file", "/nonexistent/armed-oracle/x.h"),
                ],
            }],
            needle: "names no Debian package",
        },
        Case {
            label: "a nested arming no hosted job states",
            script: concat!(
                "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
                "run_layer Ewire layer_e\nWZ_NOWHERE_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n",
            ),
            rows: tcpdump(),
            needle: "no `env:` block of ci.yml",
        },
        Case {
            label: "a nested arming of a flag with a row",
            script: concat!(
                "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
                "run_layer Ewire layer_e\nWZ_TCPDUMP_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n",
            ),
            rows: tcpdump(),
            needle: "has a row of machine oracles",
        },
        Case {
            label: "a nested arming of an unregistered layer",
            script: concat!(
                "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
                "run_layer Ewire layer_e\nWZ_PICO_REQUIRE=1 bash scripts/run-ci.sh --layer Nowhere\n",
            ),
            rows: tcpdump(),
            needle: "does not register with `run_layer`",
        },
    ]
}

/// The clean control: an arming and both shapes of prose about it, and a nested arming the
/// hosted ci.yml states, of a registered layer.
const CONTROL: &str = concat!(
    "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
    "# WZ_TCPDUMP_REQUIRE=1 turns the skip into a failure\n",
    "    echo \"  SKIP (set WZ_TCPDUMP_REQUIRE=1 \u{2014} makes it fail)\"\n",
    "run_layer Ewire layer_e\nWZ_PICO_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n",
);

/// The real providers of the oracles `rows` name.
fn providers_for(rows: &[Row]) -> Vec<(Oracle, &'static str)> {
    let named: BTreeSet<Oracle> = rows
        .iter()
        .flat_map(|row| row.oracles.iter().copied())
        .collect();
    PROVIDED_BY
        .iter()
        .filter(|(key, _)| named.contains(key))
        .copied()
        .collect()
}

/// The selftest's failures over the tree's ci.yml and test sources, the presence test included
/// when `presence` is set.
fn selftest_failures(corpus: &Corpus, presence: bool) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let cases = cases();
    for case in &cases {
        let provided = providers_for(&case.rows);
        let tables = Tables {
            rows: &case.rows,
            provided: &provided,
        };
        let report = check_text(corpus, &tables, case.script);
        if report.code == 0 || !report.stdout.contains(case.needle) {
            failures.push(format!(
                "{}: rc={}, output did not carry {}",
                case.label,
                report.code,
                py::py_repr_str(case.needle)
            ));
        }
    }
    let one = [real_row("WZ_TCPDUMP_REQUIRE")];
    let stray = [(("file", "/usr/include/pcap/dlt.h"), "libpcap-dev")];
    let report = check_text(
        corpus,
        &Tables {
            rows: &one,
            provided: &stray,
        },
        "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
    );
    if report.code == 0 || !report.stdout.contains("no row's oracle is") {
        failures.push(format!(
            "a package for an oracle no row names: rc={}, not refused for that reason",
            report.code
        ));
    }
    let provided = providers_for(&one);
    let report = check_text(
        corpus,
        &Tables {
            rows: &one,
            provided: &provided,
        },
        CONTROL,
    );
    if report.code != 0 {
        failures.push(format!("the clean control was refused: {}", report.stdout));
    }
    let (commands, packages) = requirements(&REAL, "WZ_PROTOC_REQUIRE");
    if commands != ["protoc"] || packages != ["libprotobuf-dev"] {
        failures.push(format!(
            "WZ_PROTOC_REQUIRE asks commands {} and packages {}; \
             want ['protoc'] and ['libprotobuf-dev']",
            py_str_list(&commands),
            py_str_list(&packages)
        ));
    }
    if presence {
        for (kind, name, want) in PRESENCE {
            let got = run_probe(kind, name, None);
            if got != want {
                failures.push(format!(
                    "the presence test for {kind} `{name}` answered {} and \
                     must answer {}; a probe that cannot tell present from \
                     absent reports every machine as provisioned",
                    py_bool(got),
                    py_bool(want)
                ));
            }
        }
    }
    let empty = Tables {
        rows: &[],
        provided: PROVIDED_BY,
    };
    if probe(&empty, None).code == 0 {
        failures.push("an empty ROWS table reported the machine as ready".to_string());
    }
    (failures, cases.len())
}

const PRESENCE: [(&str, &str, bool); 6] = [
    ("file", "/etc/protocols", true),
    ("file", "/nonexistent/armed-oracle-probe/dlt.h", false),
    ("program", "sh", true),
    ("program", "armed-oracle-no-such-program", false),
    ("python-module", "sys", true),
    ("python-module", "armed_oracle_no_such_module", false),
];

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// The gate.
pub struct ArmedOracle;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ArmedOracle;

/// The usage line as argparse wraps it at 78 columns.
const USAGE: &str = "usage: armed_oracle_census.py [-h] (--check | --probe | --selftest)
                              [--host HOST]";

const HELP: &str = "
options:
  -h, --help   show this help message and exit
  --check
  --probe
  --selftest
  --host HOST  probe this ssh alias instead";

impl Gate for ArmedOracle {
    fn python(&self) -> &'static str {
        "scripts/lib/armed_oracle_census.py"
    }

    /// The argparse of the script: one of `--check`, `--probe` and `--selftest` is required,
    /// and `--host H` goes with `--probe`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let options = ["--help", "--check", "--probe", "--selftest", "--host"];
        let mut modes: Vec<&str> = Vec::new();
        let mut host: Option<String> = None;
        let mut unknown: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < argv.len() {
            let arg = argv[i].as_str();
            let (flag, attached) = match arg.split_once('=') {
                Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
                _ => (arg, None),
            };
            let resolved = if flag == "-h" {
                Some("--help")
            } else if flag.starts_with("--") && flag != "--" {
                let matches: Vec<&str> = options
                    .iter()
                    .copied()
                    .filter(|option| *option == flag || option.starts_with(flag))
                    .collect();
                match matches.as_slice() {
                    [] => None,
                    [one] => Some(*one),
                    many => {
                        if let Some(exact) = many.iter().find(|option| **option == flag) {
                            Some(*exact)
                        } else {
                            return Report::usage_error(
                                USAGE,
                                prog,
                                &format!(
                                    "ambiguous option: {flag} could match {}",
                                    many.join(", ")
                                ),
                            );
                        }
                    }
                }
            } else {
                None
            };
            match resolved {
                Some("--help") => {
                    let mut report = Report::default();
                    report.out(format!("{USAGE}\n{HELP}"));
                    return report;
                }
                Some("--host") => match attached {
                    Some(value) => host = Some(value.to_string()),
                    None => match argv.get(i + 1) {
                        Some(next) if !next.starts_with('-') => {
                            host = Some(next.clone());
                            i += 1;
                        }
                        _ => {
                            return Report::usage_error(
                                USAGE,
                                prog,
                                "argument --host: expected one argument",
                            )
                        }
                    },
                },
                Some(mode) => {
                    if let Some(value) = attached {
                        return Report::usage_error(
                            USAGE,
                            prog,
                            &format!("argument {mode}: ignored explicit argument '{value}'"),
                        );
                    }
                    if let Some(other) = modes.iter().find(|other| **other != mode) {
                        return Report::usage_error(
                            USAGE,
                            prog,
                            &format!("argument {mode}: not allowed with argument {other}"),
                        );
                    }
                    modes.push(mode);
                }
                None => unknown.push(arg),
            }
            i += 1;
        }
        if modes.is_empty() {
            return Report::usage_error(
                USAGE,
                prog,
                "one of the arguments --check --probe --selftest is required",
            );
        }
        if !unknown.is_empty() {
            return Report::usage_error(
                USAGE,
                prog,
                &format!("unrecognized arguments: {}", unknown.join(" ")),
            );
        }
        let mode = modes[0];
        if host.as_deref().is_some_and(|h| !h.is_empty()) && mode != "--probe" {
            return Report::usage_error(USAGE, prog, "--host only means anything with --probe");
        }
        match mode {
            "--selftest" => self.selftest(cx),
            "--probe" => probe(&REAL, host.as_deref().filter(|h| !h.is_empty())),
            _ => self.check(cx),
        }
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("armed-oracle: FAIL -- {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("armed-oracle: FAIL -- {e}")),
        };
        let (failures, cases) = selftest_failures(corpus, true);
        let mut report = Report::default();
        if !failures.is_empty() {
            report.out("armed-oracle: SELFTEST FAIL");
            for failure in &failures {
                report.out(format!("  {failure}"));
            }
            report.code = 1;
            return report;
        }
        report.out(format!(
            "  armed-oracle selftest OK -- {cases} damage probe(s) refused \
             for their own stated reason (an arming with no row, a row nothing \
             arms, an assignment in neither shape, an oracle the test does not \
             name, a row naming none, a file oracle with no package, and a nested-lane \
             arming with no hosted statement, with a row, or of no layer) and a package \
             for an oracle no row names is refused; a clean script carrying an arming AND both \
             shapes of prose about it passes; the presence test tells a present \
             file, program and python module from an absent one in all six \
             directions; and an \
             emptied table refuses to call a machine ready"
        ));
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{
        armings, cases, check_text, nested_armings, probe_command, providers_for, real_row,
        selftest_failures, shlex_quote, unclassifiable, Tables, CONTROL, REAL,
    };
    use wz_corpus::Corpus;

    /// The files the selftest reads from the tree: the row's test and a ci.yml that arms the
    /// nested flag of the control.
    fn tree() -> Corpus {
        Corpus::in_memory([
            (
                "crates/wz-integration-tests/tests/it/files/bsd_af_tcpdump_adjudicator.rs",
                "// WZ_TCPDUMP_REQUIRE arms this; it runs tcpdump.\n",
            ),
            (
                "crates/wz-integration-tests/tests/it/main.rs",
                "mod files;\n",
            ),
            (
                ".github/workflows/ci.yml",
                "jobs:\n  e:\n    env:\n      WZ_PICO_REQUIRE: \"1\"\n",
            ),
        ])
    }

    #[test]
    fn armed_oracle_refuses_each_damage_for_its_own_reason_and_passes_the_control() {
        let (failures, count) = selftest_failures(&tree(), false);
        assert_eq!(failures, Vec::<String>::new());
        assert_eq!(count, 9);
    }

    #[test]
    fn armed_oracle_passes_the_clean_control_with_both_shapes_of_prose() {
        let one = [real_row("WZ_TCPDUMP_REQUIRE")];
        let provided = providers_for(&one);
        let report = check_text(
            &tree(),
            &Tables {
                rows: &one,
                provided: &provided,
            },
            CONTROL,
        );
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.contains("1 nested-lane arming(s)"));
        assert!(report.stdout.contains("the 1 oracle(s)"));
    }

    #[test]
    fn armed_oracle_names_a_missing_test_and_every_case_its_needle() {
        let empty = Corpus::in_memory([("README.md", "")]);
        let report = check_text(&empty, &REAL, "WZ_TCPDUMP_REQUIRE=1 cargo test\n");
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains(
            "`WZ_TCPDUMP_REQUIRE`'s row names `bsd_af_tcpdump_adjudicator.rs`, which is not a file"
        ));
        assert_eq!(cases().len(), 9);
    }

    #[test]
    fn armed_oracle_reads_armings_prose_and_nested_runs_by_position() {
        let text = "A=1\nWZ_X_REQUIRE=1 cargo t\n# WZ_Y_REQUIRE=1 bash\necho WZ_Z_REQUIRE=1 x\nWZ_W_REQUIRE=1 env y\n";
        assert_eq!(
            armings(text).into_iter().collect::<Vec<_>>(),
            ["WZ_X_REQUIRE"]
        );
        assert_eq!(
            unclassifiable(text),
            [(5, "WZ_W_REQUIRE".to_string(), "env".to_string())]
        );
        let nested = "WZ_P_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n# WZ_Q_REQUIRE=1 bash scripts/run-ci.sh --layer X\n";
        assert_eq!(
            nested_armings(nested),
            [(1, "WZ_P_REQUIRE".to_string(), "Ewire".to_string())]
        );
        assert!(unclassifiable(nested).is_empty());
    }

    #[test]
    fn armed_oracle_quotes_its_probe_commands_as_shlex_does() {
        assert_eq!(
            probe_command("file", "/etc/protocols"),
            "test -r /etc/protocols"
        );
        assert_eq!(
            probe_command("python-module", "yaml"),
            "python3 -c 'import yaml' >/dev/null 2>&1"
        );
        assert_eq!(
            probe_command("program", "cc"),
            "command -v cc >/dev/null 2>&1"
        );
        assert_eq!(shlex_quote("it's"), "'it'\"'\"'s'");
        assert_eq!(shlex_quote(""), "''");
    }
}
