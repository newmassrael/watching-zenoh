// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `tool-install-inputs-gate`: a tool of `bx.toml` whose `install` runs a program of this
//! repository lists in `install_inputs` every file of the repository that program reads.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! tool_install_inputs_gate`. It has no script: it was written here.
//!
//! # Why
//!
//! bx builds a tool into a machine's store from a copy that holds the entry's `install_inputs` and
//! nothing else of the tree, so a file the install reads and the entry does not list is absent
//! where it runs, and the build fails on the machine that needs the tool. A file of a submodule
//! is in that copy when the entry lists it: bx reads it at the commit of the gitlink. Both were
//! missed by `[tools.arm-gnu-toolchain]`, whose script ran the submodule's installer and whose
//! entry did not list it (2026-12-10, a provisioning run on a build machine).
//!
//! # The rule
//!
//! For each `[tools.<name>]` with an `install`, the programs it reads are the files of the tree
//! its command names, and, followed from each program that is a shell or Python script, the files
//! of the tree that program names: in a shell script, a path written from the start of a word or
//! after a variable that holds the checkout (its name holds `root`, `repo` or `checkout`),
//! outside whole-line comments; in a Python script, a path in a string literal that is no
//! docstring, and a module it imports from its own directory. A path assembled from pieces is
//! not seen. A finding is:
//!
//! 1. a file of the tree read and not listed (a directory read stands for every file below it);
//! 2. a path at or below a submodule's gitlink read and not listed by its own name (what a file of
//!    a submodule reads is not followed: the tree holds no text of it);
//! 3. a listed input neither the tree nor a submodule of it holds.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::LazyLock;

use regex::Regex;
use wz_corpus::pytok::{self, FPart, Tok};
use wz_corpus::shell::executed;
use wz_corpus::{Corpus, Entry};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5): the
/// declaration and any file of the tree an install may name.
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures are texts in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The declaration, relative to the root.
pub const DECL: &str = "bx.toml";

/// A path of the tree as a script writes it: its top directory is one of the tree's, and the
/// variable before it, when there is one, is captured to judge whether it holds the checkout.
static TREE_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?/)?((?:\.github|scripts|vendor|deploy|crates|tools|docs|sources)/[A-Za-z0-9_.+@/-]*[A-Za-z0-9_])",
    )
    .expect("a pattern")
});
/// A variable whose value is the checkout, by its name.
static CHECKOUT_VAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)root|repo|checkout").expect("a pattern"));

/// What a path of the tree is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// At or below a submodule's gitlink.
    Submodule,
    Absent,
}

/// The tree as the rule reads it.
pub trait View {
    /// What `path` is.
    fn kind(&self, path: &str) -> Kind;
    /// The text of the file `path`, None when it is none or not UTF-8.
    fn text(&self, path: &str) -> Option<String>;
    /// Every file below the directory `path`, sorted.
    fn files_under(&self, path: &str) -> Vec<String>;
}

/// A corpus as a [`View`].
struct CorpusView<'c> {
    corpus: &'c Corpus,
    gitlinks: Vec<String>,
}

impl View for CorpusView<'_> {
    fn kind(&self, path: &str) -> Kind {
        if self.gitlinks.iter().any(|g| {
            path == g
                || path
                    .strip_prefix(g.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        }) {
            Kind::Submodule
        } else if matches!(self.corpus.entries().get(path), Some(Entry::Blob { .. })) {
            Kind::File
        } else if self.corpus.under(path).is_empty() {
            Kind::Absent
        } else {
            Kind::Dir
        }
    }

    fn text(&self, path: &str) -> Option<String> {
        self.corpus.text(path).ok().flatten().map(str::to_string)
    }

    fn files_under(&self, path: &str) -> Vec<String> {
        self.corpus
            .under(path)
            .into_iter()
            .filter(|p| {
                matches!(
                    self.corpus.entries().get(p.as_str()),
                    Some(Entry::Blob { .. })
                )
            })
            .collect()
    }
}

/// The paths of the tree a shell text names (see the module's rule).
pub fn shell_paths(text: &str) -> BTreeSet<String> {
    let body = executed(text);
    let mut out = BTreeSet::new();
    for m in TREE_PATH.captures_iter(&body) {
        let whole = m.get(0).expect("the match");
        let path = m.get(3).expect("the path").as_str();
        match m.get(2) {
            Some(var) => {
                if CHECKOUT_VAR.is_match(var.as_str()) {
                    out.insert(path.to_string());
                }
            }
            None => {
                let before = body[..whole.start()].chars().next_back();
                if !before.is_some_and(|c| c.is_ascii_alphanumeric() || "_./-$}".contains(c)) {
                    out.insert(path.to_string());
                }
            }
        }
    }
    out
}

/// The paths of the tree a string value names, each from the start of a word.
fn string_paths(value: &str, out: &mut BTreeSet<String>) {
    for m in TREE_PATH.captures_iter(value) {
        let whole = m.get(0).expect("the match");
        let before = value[..whole.start()].chars().next_back();
        if m.get(1).is_none()
            && !before.is_some_and(|c| c.is_ascii_alphanumeric() || "_./-$}".contains(c))
        {
            out.insert(m.get(3).expect("the path").as_str().to_string());
        }
    }
}

/// The paths of the tree a Python text names and the modules it imports (see the module's
/// rule): (paths, module names). Err when the tokenizer refuses the text.
pub fn python_reads(text: &str) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let tokens = pytok::tokenize(text)?;
    let mut paths = BTreeSet::new();
    let mut modules = BTreeSet::new();
    let starts_line =
        |i: usize| i == 0 || matches!(tokens[i - 1].tok, Tok::Newline | Tok::Indent | Tok::Dedent);
    for (i, token) in tokens.iter().enumerate() {
        match &token.tok {
            Tok::Str {
                bytes: false,
                value,
            } => {
                let alone =
                    starts_line(i) && tokens.get(i + 1).is_some_and(|t| t.tok == Tok::Newline);
                if !alone {
                    string_paths(value, &mut paths);
                }
            }
            Tok::FStr(parts) => {
                for part in parts {
                    if let FPart::Lit { text, .. } = part {
                        string_paths(text, &mut paths);
                    }
                }
            }
            Tok::Name(word) if starts_line(i) && (word == "import" || word == "from") => {
                let mut j = i + 1;
                while let Some(Tok::Name(name)) = tokens.get(j).map(|t| &t.tok) {
                    if name != "import" {
                        modules.insert(name.clone());
                    }
                    if word == "from" {
                        break;
                    }
                    j += 1;
                    if tokens.get(j).is_some_and(|t| t.tok == Tok::Op(",")) {
                        j += 1;
                    } else {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    Ok((paths, modules))
}

/// The directory of a tree path, "" at the root.
fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Whether `path` is listed by `inputs`: one of them, or below one that is a directory.
fn listed(path: &str, inputs: &[String]) -> bool {
    inputs.iter().any(|i| {
        path == i
            || path
                .strip_prefix(i.as_str())
                .is_some_and(|r| r.starts_with('/'))
    })
}

/// The findings of one tool: `install` its command, `inputs` its `install_inputs`.
pub fn tool_findings(name: &str, install: &str, inputs: &[String], view: &dyn View) -> Vec<String> {
    let mut out = Vec::new();
    for input in inputs {
        if view.kind(input) == Kind::Absent {
            out.push(format!(
                "[tools.{name}] lists {input}, which the tree does not hold"
            ));
        }
    }
    // Each program read, with the program that named it, from the command's own words.
    let mut queue: VecDeque<(String, String)> = string_seed(install)
        .into_iter()
        .map(|p| (p, "its install command".to_string()))
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut said: BTreeSet<String> = BTreeSet::new();
    while let Some((path, by)) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let files = match view.kind(&path) {
            Kind::Absent => continue,
            Kind::Submodule => {
                if !inputs.contains(&path) {
                    out.push(format!(
                        "[tools.{name}]: {by} reads {path}, a file of a submodule, which install_inputs does not list"
                    ));
                }
                continue;
            }
            Kind::File => vec![path.clone()],
            Kind::Dir => view.files_under(&path),
        };
        for file in files {
            if !listed(&file, inputs) && said.insert(file.clone()) {
                out.push(format!(
                    "[tools.{name}]: {by} reads {file}, which install_inputs does not list"
                ));
            }
            let Some(text) = view.text(&file) else {
                continue;
            };
            let named = if file.ends_with(".py") {
                match python_reads(&text) {
                    Ok((paths, modules)) => {
                        let dir = dir_of(&file);
                        let mut named = paths;
                        for module in modules {
                            let sibling = if dir.is_empty() {
                                format!("{module}.py")
                            } else {
                                format!("{dir}/{module}.py")
                            };
                            if view.kind(&sibling) == Kind::File {
                                named.insert(sibling);
                            }
                        }
                        named
                    }
                    Err(e) => {
                        out.push(format!(
                            "[tools.{name}]: {file} does not read as Python: {e}"
                        ));
                        continue;
                    }
                }
            } else if file.ends_with(".sh") || text.starts_with("#!") {
                shell_paths(&text)
            } else {
                continue;
            };
            for next in named {
                queue.push_back((next, file.clone()));
            }
        }
    }
    out
}

/// The paths of the tree an install command names, each from the start of a word.
fn string_seed(install: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    string_paths(install, &mut out);
    out
}

/// The tools of a declaration with an `install`: (name, install, install_inputs), by name.
pub fn installed_tools(text: &str) -> Result<Vec<(String, String, Vec<String>)>, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
    let mut out = BTreeMap::new();
    // The form of platform tables holds them in the Linux platform's table (bx RFC 0002, section 7).
    let declared = match table.get("platform") {
        Some(platforms) => platforms.get("linux").and_then(|p| p.get("tools")),
        None => table.get("tools"),
    };
    let Some(tools) = declared.and_then(toml::Value::as_table) else {
        return Ok(Vec::new());
    };
    for (name, entry) in tools {
        let Some(install) = entry.get("install").and_then(toml::Value::as_str) else {
            continue;
        };
        let inputs = match entry.get("install_inputs") {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .ok_or_else(|| format!("[tools.{name}] install_inputs is no list of strings"))?,
        };
        out.insert(name.clone(), (install.to_string(), inputs));
    }
    Ok(out
        .into_iter()
        .map(|(n, (i, inputs))| (n, i, inputs))
        .collect())
}

/// The rule over a declaration and a tree.
pub fn run(decl: &str, view: &dyn View) -> Report {
    let tools = match installed_tools(decl) {
        Ok(tools) => tools,
        Err(e) => return Report::refused(format!("tool-install-inputs-gate: {DECL}: {e}")),
    };
    let mut findings = Vec::new();
    for (name, install, inputs) in &tools {
        findings.extend(tool_findings(name, install, inputs, view));
    }
    let mut report = Report::default();
    report.out(format!(
        "tool-install-inputs-gate: {} tool(s) installed by a command, {} finding(s)",
        tools.len(),
        findings.len()
    ));
    for finding in &findings {
        report.err(format!("  {finding}"));
    }
    if !findings.is_empty() {
        report.code = 1;
    }
    report
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(format!("tool-install-inputs-gate: {e}")),
    };
    let decl = match corpus.text(DECL) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => {
            return Report::refused(format!("tool-install-inputs-gate: no {DECL} in the tree"))
        }
        Err(e) => return Report::refused(format!("tool-install-inputs-gate: {DECL}: {e}")),
    };
    let view = CorpusView {
        corpus,
        gitlinks: corpus.gitlinks().into_keys().collect(),
    };
    run(&decl, &view)
}

/// A tree of texts in memory, for the selftest and the tests.
pub struct Fixture {
    pub files: BTreeMap<String, String>,
    pub gitlinks: Vec<String>,
}

impl View for Fixture {
    fn kind(&self, path: &str) -> Kind {
        let prefix = format!("{path}/");
        if self.gitlinks.iter().any(|g| {
            path == g
                || path
                    .strip_prefix(g.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        }) {
            Kind::Submodule
        } else if self.files.contains_key(path) {
            Kind::File
        } else if self.files.keys().any(|p| p.starts_with(&prefix)) {
            Kind::Dir
        } else {
            Kind::Absent
        }
    }

    fn text(&self, path: &str) -> Option<String> {
        self.files.get(path).cloned()
    }

    fn files_under(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}/");
        self.files
            .keys()
            .filter(|p| p.starts_with(&prefix))
            .cloned()
            .collect()
    }
}

/// The selftest's tree: each tool of its declaration is one case the rule must judge.
pub fn fixture() -> (String, Fixture) {
    let decl = concat!(
        "[tools.listed]\n",
        "install = \"P={prefix} bash scripts/install-listed.sh\"\n",
        "install_inputs = [\"scripts/install-listed.sh\", \"scripts/listed.pins\", \"scripts/lib/common.sh\", \"scripts/lib/shim\"]\n",
        "[tools.unlisted]\n",
        "install = \"bash scripts/install-unlisted.sh\"\n",
        "install_inputs = [\"scripts/install-unlisted.sh\"]\n",
        "[tools.submodule]\n",
        "install = \"bash scripts/install-sub.sh\"\n",
        "install_inputs = [\"scripts/install-sub.sh\"]\n",
        "[tools.submodule-listed]\n",
        "install = \"bash vendor/sub/install.sh {prefix}\"\n",
        "install_inputs = [\"vendor/sub/install.sh\", \"vendor/sub/pins.json\"]\n",
        "[tools.python]\n",
        "install = \"python3 scripts/lib/fetcher.py --store x\"\n",
        "install_inputs = [\"scripts/lib/fetcher.py\", \"scripts/fetcher.json\"]\n",
        "[tools.gone]\n",
        "install = \"cargo install x\"\n",
        "install_inputs = [\"scripts/gone.sh\"]\n",
        "[tools.none]\n",
        "install = \"cargo install --root {prefix} y\"\n",
    )
    .to_string();
    let files: BTreeMap<String, String> = [
        (
            "scripts/install-listed.sh",
            concat!(
                "#!/usr/bin/env bash\n",
                "# scripts/unread-in-a-comment.sh is a comment, and $OTHER/scripts/elsewhere.sh is not the tree\n",
                "ROOT=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")/..\" && pwd)\"\n",
                "source \"$ROOT/scripts/listed.pins\"\n",
                "source \"${ROOT}/scripts/lib/common.sh\"\n",
                "run \"$ZEPHYR/scripts/requirements.txt\"\n",
            ),
        ),
        ("scripts/listed.pins", "REV=\"1\"\n"),
        ("scripts/lib/common.sh", "PATH=\"$_checkout/scripts/lib/shim:$PATH\"\n"),
        ("scripts/lib/shim/cargo", "#!/bin/sh\nexec cargo \"$@\"\n"),
        ("scripts/unread-in-a-comment.sh", "true\n"),
        ("scripts/elsewhere.sh", "true\n"),
        ("scripts/requirements.txt", "x\n"),
        (
            "scripts/install-unlisted.sh",
            "#!/usr/bin/env bash\nrepo_root=\"$(git rev-parse --show-toplevel)\"\nsource \"$repo_root/scripts/lib/common.sh\"\n",
        ),
        (
            "scripts/install-sub.sh",
            "#!/usr/bin/env bash\nROOT=..\nexec bash \"$ROOT/vendor/sub/install.sh\"\n",
        ),
        (
            "scripts/lib/fetcher.py",
            concat!(
                "\"\"\"Reads scripts/docstring-only.json in its docstring alone.\"\"\"\n",
                "import os\n",
                "import helper\n",
                "PINS = \"scripts/fetcher.json\"\n",
                "def f():\n",
                "    \"\"\"scripts/also-docstring.json\"\"\"\n",
                "    return PINS\n",
            ),
        ),
        ("scripts/lib/helper.py", "X = 1\n"),
        ("scripts/fetcher.json", "{}\n"),
        ("scripts/docstring-only.json", "{}\n"),
        ("scripts/also-docstring.json", "{}\n"),
    ]
    .into_iter()
    .map(|(p, t)| (p.to_string(), t.to_string()))
    .collect();
    (
        decl,
        Fixture {
            files,
            gitlinks: vec!["vendor/sub".to_string()],
        },
    )
}

/// The findings the selftest's tree must give, in the rule's order.
pub const FIXTURE_FINDINGS: [&str; 5] = [
    "[tools.gone] lists scripts/gone.sh, which the tree does not hold",
    "[tools.python]: scripts/lib/fetcher.py reads scripts/lib/helper.py, which install_inputs does not list",
    "[tools.submodule]: scripts/install-sub.sh reads vendor/sub/install.sh, a file of a submodule, which install_inputs does not list",
    "[tools.unlisted]: scripts/install-unlisted.sh reads scripts/lib/common.sh, which install_inputs does not list",
    "[tools.unlisted]: scripts/lib/common.sh reads scripts/lib/shim/cargo, which install_inputs does not list",
];

fn selftest() -> Report {
    let (decl, tree) = fixture();
    let got = run(&decl, &tree);
    let want: String = FIXTURE_FINDINGS
        .iter()
        .map(|f| format!("  {f}\n"))
        .collect();
    let mut report = Report::default();
    if got.code != 1 || got.stderr != want {
        report.err(format!(
            "tool-install-inputs-gate selftest: the fixture gave code {} and\n{}instead of\n{want}",
            got.code, got.stderr
        ));
        report.code = 1;
        return report;
    }
    report.out("tool-install-inputs-gate selftest: ok");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ToolInstallInputsGate;

/// The gate.
pub struct ToolInstallInputsGate;

impl Gate for ToolInstallInputsGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify tool_install_inputs_gate")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [] => check(cx),
            _ => {
                let mut report = Report::default();
                report.err("usage: wz-verify tool_install_inputs_gate [--selftest]");
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_install_inputs_gate_is_wired_under_its_own_name() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "tool_install_inputs_gate");
    }

    #[test]
    fn tool_install_inputs_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
    }

    #[test]
    fn tool_install_inputs_gate_finds_each_unlisted_read_once() {
        let (decl, tree) = fixture();
        let report = run(&decl, &tree);
        assert_eq!(report.code, 1);
        let got: Vec<&str> = report.stderr.lines().map(str::trim_start).collect();
        assert_eq!(got, FIXTURE_FINDINGS);
        assert_eq!(
            report.stdout,
            "tool-install-inputs-gate: 7 tool(s) installed by a command, 5 finding(s)\n"
        );
    }

    #[test]
    fn tool_install_inputs_gate_reads_a_shell_path_only_from_the_checkout() {
        let got = shell_paths(concat!(
            "# scripts/comment.sh\n",
            "a=\"$ROOT/scripts/a.sh\" b=$ZEPHYR/scripts/b.txt\n",
            "c=\"${repo_root}/deploy/c.json\" d=/opt/scripts/d.sh e=scripts/e.sh\n",
        ));
        let want: BTreeSet<String> = ["deploy/c.json", "scripts/a.sh", "scripts/e.sh"]
            .map(String::from)
            .into();
        assert_eq!(got, want);
    }

    #[test]
    fn tool_install_inputs_gate_leaves_out_a_docstring_and_follows_an_import() {
        let (paths, modules) = python_reads(
            "\"\"\"scripts/doc.json\"\"\"\nimport os, sibling\nfrom other import x\nP = \"scripts/p.json\"\n",
        )
        .expect("python");
        assert_eq!(paths, ["scripts/p.json".to_string()].into());
        assert_eq!(modules, ["os", "other", "sibling"].map(String::from).into());
    }

    #[test]
    fn tool_install_inputs_gate_passes_a_tool_that_lists_what_it_reads() {
        let (decl, tree) = fixture();
        let only: String = decl
            .split("[tools.unlisted]")
            .next()
            .expect("a head")
            .to_string();
        let report = run(&only, &tree);
        assert_eq!(report.code, 0, "{}", report.stderr);
    }

    #[test]
    fn tool_install_inputs_gate_reads_the_linux_platforms_tools_in_the_form_of_platform_tables() {
        let (decl, tree) = fixture();
        let tabled = format!(
            "[platform.linux]\nos = \"linux\"\n{}[platform.windows.tools.other]\ninstall = \"bash scripts/gone.sh\"\n",
            decl.replace("[tools.", "[platform.linux.tools.")
        );
        let report = run(&tabled, &tree);
        assert_eq!(report.code, 1);
        let got: Vec<&str> = report.stderr.lines().map(str::trim_start).collect();
        assert_eq!(got, FIXTURE_FINDINGS);
        // The tables of another platform add no tool: the count is the short form's.
        assert_eq!(report.stdout, run(&decl, &tree).stdout);
    }

    /// A file of a submodule is read by its own name: a directory above it lists no file bx reads.
    #[test]
    fn tool_install_inputs_gate_takes_a_submodule_file_only_as_listed() {
        let (_, tree) = fixture();
        let found = |inputs: &[&str]| {
            let inputs: Vec<String> = inputs.iter().map(|i| i.to_string()).collect();
            tool_findings("t", "bash vendor/sub/install.sh {prefix}", &inputs, &tree)
        };
        assert_eq!(found(&["vendor/sub/install.sh"]), Vec::<String>::new());
        for inputs in [&["vendor/sub"][..], &["vendor/sub/other.sh"][..], &[][..]] {
            assert_eq!(
                found(inputs),
                ["[tools.t]: its install command reads vendor/sub/install.sh, a file of a submodule, which install_inputs does not list"],
                "{inputs:?}"
            );
        }
    }
}
