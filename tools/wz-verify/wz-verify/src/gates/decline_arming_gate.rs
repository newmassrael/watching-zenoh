// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `decline-arming`: every hosted caller of `run-ci.sh` arms the decline assertion, and every
//! local one does not.
//!
//! The port of `scripts/lib/decline_arming_gate.py`, whose docstring states the three
//! populations (hosted workflow steps, hook lines, other executable callers) and the consumer
//! arm. The gate reads a [`Files`] view: the corpus's files for the real tree, built files for
//! the selftest's fixtures and for its mirror of this repository's callers.
//!
//! Deliberate differences:
//!
//! 1. The executable population is the corpus's files (tracked, and untracked ones git does
//!    not ignore) where the script lists `git ls-files`; a file is executable when git lists it
//!    `100755` or it starts with `#!`. A tracked symlink is executable only by its shebang.
//! 2. A directory is there when the tree holds a file under it: an empty `.github/workflows` is
//!    refused as no directory, where the script reports a hosted side with no subject.
//! 3. A workflow that is not YAML is refused with the YAML reader's own reason after the path.
//! 4. `--root` names a work tree git can list; the script also reads a plain directory.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{safe_load, Y};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Report};
use crate::text::{py_str, py_str_list};

const VAR: &str = "WZ_DECLINED_EXPECT";
const RUNCI: &str = "run-ci.sh";
const WORKFLOW_DIR: &str = ".github/workflows";
const HOOK_DIR: &str = ".githooks";

/// A shell line that executes run-ci.sh, as opposed to naming it in prose.
static SHELL_CALL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:^|[;&|]|\bif\s+!?\s*|\bthen\s+)\s*(?:\S+=\S*\s+)*(?:bash|sh)\s+\S*run-ci\.sh\b",
        pyre::NONE,
    )
});

/// An argv-list call, which is how a Python harness spawns the script.
static ARGV_CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""--layer""#, pyre::NONE));

static EXPORTED: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"^\s*export\s+{VAR}\b"), pyre::M));

/// The gate.
pub struct DeclineArming;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DeclineArming;

/// One file of the tree the gate reads.
#[derive(Clone, Debug)]
pub struct Node {
    path: String,
    executable: bool,
    /// The text as `read_text(encoding="utf-8")` gives it; none when it is not UTF-8.
    text: Option<String>,
}

impl Node {
    fn new(path: &str, executable: bool, text: &str) -> Node {
        Node {
            path: path.to_string(),
            executable: executable || text.starts_with("#!"),
            text: Some(text.to_string()),
        }
    }
}

/// The files of a tree, and the root its messages name.
#[derive(Clone, Debug)]
pub struct Files {
    root: PathBuf,
    files: Vec<Node>,
}

impl Files {
    /// The corpus's files, each executable by its mode or its shebang.
    fn of_corpus(corpus: &Corpus, root: &Path) -> Files {
        let files = corpus
            .entries()
            .iter()
            .filter(|(_, entry)| entry.is_blob())
            .filter_map(|(path, entry)| {
                let bytes = corpus.read(path).ok()??;
                let text = std::str::from_utf8(bytes).ok().map(py::universal_newlines);
                Some(Node {
                    path: path.clone(),
                    executable: entry.mode() == "100755" || bytes.starts_with(b"#!"),
                    text,
                })
            })
            .collect();
        Files {
            root: root.to_path_buf(),
            files,
        }
    }

    fn shown(&self, rel: &str) -> String {
        self.root.join(rel).display().to_string()
    }

    fn has_dir(&self, dir: &str) -> bool {
        let prefix = format!("{dir}/");
        self.files.iter().any(|f| f.path.starts_with(&prefix))
    }

    /// The files directly in `dir`, by name.
    fn children(&self, dir: &str) -> Vec<&Node> {
        let prefix = format!("{dir}/");
        let mut out: Vec<&Node> = self
            .files
            .iter()
            .filter(|f| {
                f.path
                    .strip_prefix(&prefix)
                    .is_some_and(|rest| !rest.contains('/'))
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn get_mut(&mut self, path: &str) -> Option<&mut Node> {
        self.files.iter_mut().find(|f| f.path == path)
    }

    fn get(&self, path: &str) -> Option<&Node> {
        self.files.iter().find(|f| f.path == path)
    }
}

fn workflow_files(tree: &Files) -> Result<Vec<&Node>, String> {
    if !tree.has_dir(WORKFLOW_DIR) {
        return Err(format!(
            "{WORKFLOW_DIR} is not a directory -- no hosted caller can be read"
        ));
    }
    Ok(tree
        .children(WORKFLOW_DIR)
        .into_iter()
        .filter(|f| f.path.ends_with(".yml") || f.path.ends_with(".yaml"))
        .collect())
}

/// Whether one env scope arms the variable: a mapping that holds the key, whatever its value.
fn arms(scope: Option<&Y>) -> bool {
    matches!(scope, Some(Y::Map(items)) if items.iter().any(|(k, _)| matches!(k, Y::Str(s) if s == VAR)))
}

/// A hosted caller: the workflow file, the job, the step's label and whether it is armed.
type Hosted = (String, String, String, bool);

/// `(file, job, step label, armed)` for every workflow step running run-ci.
fn hosted_callers(tree: &Files) -> Result<Vec<Hosted>, String> {
    let mut out = Vec::new();
    for node in workflow_files(tree)? {
        let text = node.text.clone().unwrap_or_default();
        let doc = safe_load(&text)
            .map_err(|e| format!("{}: not parseable as YAML: {e}", tree.shown(&node.path)))?;
        if !matches!(doc, Y::Map(_)) {
            continue;
        }
        let wf_env = doc.get("env");
        let Some(Y::Map(jobs)) = doc.get("jobs") else {
            continue;
        };
        for (job_id, job) in jobs {
            if !matches!(job, Y::Map(_)) {
                continue;
            }
            let job_env = job.get("env");
            let Some(Y::List(steps)) = job.get("steps") else {
                continue;
            };
            for (i, step) in steps.iter().enumerate() {
                if !matches!(step, Y::Map(_)) {
                    continue;
                }
                let Some(Y::Str(script)) = step.get("run") else {
                    continue;
                };
                if !script.contains(RUNCI) {
                    continue;
                }
                let armed = arms(step.get("env")) || arms(job_env) || arms(wf_env);
                let label = match step.get("name").filter(|n| n.truthy()) {
                    Some(name) => name.py_str(),
                    None => format!("step[{i}]"),
                };
                out.push((node.path.clone(), job_id.py_str(), label, armed));
            }
        }
    }
    Ok(out)
}

/// A line caller: the file, the line, its text and whether it arms (or names) the variable.
type Caller = (String, usize, String, bool);

/// `(file, line, text, armed)` for every hook line that runs run-ci.sh.
fn local_callers(tree: &Files) -> Result<Vec<Caller>, String> {
    if !tree.has_dir(HOOK_DIR) {
        return Err(format!(
            "{HOOK_DIR} is not a directory -- no local caller can be read"
        ));
    }
    let mut out = Vec::new();
    for node in tree.children(HOOK_DIR) {
        let Some(text) = &node.text else {
            continue;
        };
        let exported = EXPORTED.is_match(text);
        for (n, line) in text.split('\n').enumerate() {
            if py::lstrip(line).starts_with('#') || !SHELL_CALL.is_match(line) {
                continue;
            }
            let armed = exported || line.contains(VAR);
            out.push((node.path.clone(), n + 1, py::strip(line).to_string(), armed));
        }
    }
    Ok(out)
}

/// `(file, line, text, names_var)` for executable callers outside both directories.
fn other_callers(tree: &Files) -> Vec<Caller> {
    let mut out = Vec::new();
    for node in tree.files.iter().filter(|f| f.executable) {
        if node.path.starts_with(WORKFLOW_DIR) || node.path.starts_with(HOOK_DIR) {
            continue;
        }
        let Some(text) = &node.text else {
            continue;
        };
        if !text.contains(RUNCI) && !text.contains("--layer") {
            continue;
        }
        let names = text.contains(VAR);
        for (n, line) in text.split('\n').enumerate() {
            let stripped = py::lstrip(line);
            if stripped.starts_with('#') {
                continue;
            }
            if SHELL_CALL.is_match(line) || (ARGV_CALL.is_match(line) && text.contains(RUNCI)) {
                out.push((node.path.clone(), n + 1, stripped.to_string(), names));
            }
        }
    }
    out
}

fn consumer_reads(tree: &Files) -> Result<bool, String> {
    let path = format!("scripts/{RUNCI}");
    match tree.get(&path) {
        None => Err(format!(
            "{} is absent -- the arming has no consumer to check",
            tree.shown(&path)
        )),
        Some(node) => Ok(node.text.as_deref().unwrap_or("").contains(VAR)),
    }
}

/// `(findings, report)`. Findings empty means the arming holds both ways.
fn check(tree: &Files) -> Result<(Vec<String>, Vec<String>), String> {
    let mut bad = Vec::new();
    let hosted = hosted_callers(tree)?;
    if hosted.is_empty() {
        bad.push(format!(
            "no workflow step runs {RUNCI} -- the hosted side of this gate has lost its \
             subject, which is not a pass"
        ));
    }
    for (f, job, label, armed) in &hosted {
        if !armed {
            bad.push(format!(
                "{f}: job `{job}` step `{label}` runs {RUNCI} with {VAR} UNSET, so the run's \
                 `ran nothing` assertion is not made at all there"
            ));
        }
    }
    let local = local_callers(tree)?;
    if local.is_empty() {
        bad.push(format!(
            "no hook line runs {RUNCI} -- the local side of this gate has lost its subject, \
             which is not a pass"
        ));
    }
    for (f, n, text, armed) in &local {
        if *armed {
            bad.push(format!(
                "{f}:{n}: a LOCAL caller arms {VAR} ({}). The hooks are fail-open by design -- \
                 a developer without shellcheck makes Layer 0 decline, and arming turns that \
                 machine fact into a refused push",
                py_str(text)
            ));
        }
    }
    let other = other_callers(tree);
    for (f, n, text, names) in &other {
        if !names {
            bad.push(format!(
                "{f}:{n}: runs {RUNCI} ({}) from outside both {WORKFLOW_DIR} and {HOOK_DIR}, \
                 and its source never names {VAR} -- so nothing records whether the assertion \
                 is armed, removed, or simply forgotten there",
                py_str(text)
            ));
        }
    }
    if !consumer_reads(tree)? {
        bad.push(format!(
            "scripts/{RUNCI} no longer reads {VAR}, so every arming in the tree is decoration"
        ));
    }
    let mut files: Vec<&String> = hosted.iter().map(|(f, ..)| f).collect();
    files.sort();
    files.dedup();
    let report = vec![format!(
        "  decline arming: OK ({} hosted call site(s) in {} workflow(s) armed, {} local call \
         site(s) deliberately not, {} other executable caller(s) naming {VAR}, consumer \
         present)",
        hosted.len(),
        files.len(),
        local.len(),
        other.len()
    )];
    Ok((bad, report))
}

// The selftest.

/// The fixture switches of the script's `_fixture`.
#[derive(Clone, Copy)]
struct Fixture {
    wf: bool,
    job: bool,
    step: bool,
    hook_armed: bool,
    consumer: bool,
    with_step: bool,
    stray: Option<&'static str>,
    md_executable: bool,
}

const FIXTURE: Fixture = Fixture {
    wf: true,
    job: false,
    step: false,
    hook_armed: false,
    consumer: true,
    with_step: true,
    stray: None,
    md_executable: false,
};

fn fixture(kw: Fixture) -> Files {
    let wf_env = if kw.wf {
        format!("  {VAR}: \"\"\n  X: \"1\"")
    } else {
        "  X: \"1\"".to_string()
    };
    let job_env = if kw.job {
        format!("    env:\n      {VAR}: \"\"")
    } else {
        String::new()
    };
    let step_env = if kw.step {
        format!("        env:\n          {VAR}: \"\"")
    } else {
        String::new()
    };
    let mut body = format!(
        "name: T\non: [push]\nenv:\n{wf_env}\njobs:\n  a:\n    runs-on: ubuntu-22.04\n{job_env}\n    \
         steps:\n      - name: lane X\n{step_env}\n        run: bash scripts/run-ci.sh --layer X\n"
    );
    if !kw.with_step {
        let head = body.split("    steps:").next().unwrap_or("").to_string();
        body = format!("{head}    steps:\n      - run: echo hi\n");
    }
    let mut call = "bash scripts/run-ci.sh --layer C1bz".to_string();
    if kw.hook_armed {
        call = format!("{VAR}= {call}");
    }
    let hook = format!(
        "#!/usr/bin/env bash\n# a comment naming scripts/run-ci.sh must not count as a call\nif \
         ! {call}; then\n  exit 1\nfi\n"
    );
    let runci = if kw.consumer {
        format!("#!/usr/bin/env bash\nif [[ -n \"${{{VAR}+set}}\" ]]; then :; fi\n")
    } else {
        "#!/usr/bin/env bash\n:\n".to_string()
    };
    let mut files = vec![
        Node::new(".github/workflows/t.yml", false, &body),
        Node::new(".githooks/pre-push", false, &hook),
        Node::new("scripts/run-ci.sh", false, &runci),
        Node::new(
            "HOWTO.md",
            kw.md_executable,
            "Run it with:\n\n    bash scripts/run-ci.sh --layer X\n",
        ),
    ];
    if let Some(stray) = kw.stray {
        let mut tool = "#!/usr/bin/env bash\n".to_string();
        if stray == "aware" {
            tool.push_str(&format!("unset {VAR}\n"));
        }
        tool.push_str("bash scripts/run-ci.sh --layer X\n");
        files.push(Node::new("scripts/tool.sh", true, &tool));
    }
    Files {
        root: PathBuf::from("/fixture"),
        files,
    }
}

/// The real tree's caller surface, copied file by file: what the mutations edit.
fn mirror(tree: &Files) -> Result<Files, String> {
    let mut files: Vec<Node> = Vec::new();
    for node in workflow_files(tree)? {
        files.push(Node::new(
            &node.path,
            false,
            node.text.as_deref().unwrap_or(""),
        ));
    }
    if !tree.has_dir(HOOK_DIR) {
        return Err(format!(
            "{HOOK_DIR} is not a directory -- no local caller can be read"
        ));
    }
    for node in tree.children(HOOK_DIR) {
        if let Some(text) = &node.text {
            files.push(Node::new(&node.path, false, text));
        }
    }
    let runci = format!("scripts/{RUNCI}");
    match tree.get(&runci) {
        Some(node) => files.push(Node::new(&runci, false, node.text.as_deref().unwrap_or(""))),
        None => return Err(format!("{}: cannot be read", tree.shown(&runci))),
    }
    Ok(Files {
        root: tree.root.join("tree"),
        files,
    })
}

/// `re.sub(pattern, repl, text, count=1)` with a replacement of the whole match.
fn sub_first(re: &Re, text: &str, repl: impl Fn(&str) -> String) -> String {
    match re.search(text) {
        Some(m) => format!(
            "{}{}{}",
            &text[..m.start()],
            repl(m.whole()),
            &text[m.end()..]
        ),
        None => text.to_string(),
    }
}

fn findings_or_error(tree: &Files) -> Vec<String> {
    match check(tree) {
        Ok((found, _)) => found,
        Err(e) => vec![format!("GateError: {e}")],
    }
}

fn text_of(tree: &Files, path: &str) -> String {
    tree.get(path)
        .and_then(|n| n.text.clone())
        .unwrap_or_default()
}

fn set_text(tree: &mut Files, path: &str, text: &str) {
    if let Some(node) = tree.get_mut(path) {
        node.text = Some(text.to_string());
        node.executable = node.executable || text.starts_with("#!");
    }
}

/// The arms whose subject is this repository, mutated on a copy of it.
fn selftest_live(tree: &Files) -> Vec<String> {
    let mut bad = Vec::new();
    match check(tree) {
        Err(e) => return vec![format!("the gate cannot read this tree: {e}")],
        Ok((found, _)) if !found.is_empty() => {
            bad.push(format!(
                "the gate is RED on the real tree: {}",
                py_str_list(&found)
            ));
        }
        Ok(_) => {}
    }
    let mut copy = match mirror(tree) {
        Ok(copy) => copy,
        Err(e) => {
            bad.push(format!("the gate cannot read this tree: {e}"));
            return bad;
        }
    };

    // M1: take the arming out of ci.yml.
    let ci = format!("{WORKFLOW_DIR}/ci.yml");
    let before = text_of(&copy, &ci);
    let line = Re::new(&format!(r"^\s*{VAR}:.*\n"), pyre::M);
    let after = sub_first(&line, &before, |_| String::new());
    if after == before {
        bad.push(format!(
            "M1 changed nothing -- ci.yml carries no `{VAR}:` line to remove"
        ));
    } else {
        set_text(&mut copy, &ci, &after);
        let found = findings_or_error(&copy);
        if !found
            .iter()
            .any(|f| f.contains("UNSET") && f.contains("ci.yml"))
        {
            bad.push(format!(
                "M1: removing ci.yml's arming did not go RED (findings={})",
                py_str_list(&found)
            ));
        }
        set_text(&mut copy, &ci, &before);
    }

    // M2: arm a local caller, at the line `local_callers` itself reports.
    let sites: Vec<Caller> = local_callers(&copy)
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.0.ends_with("pre-push"))
        .collect();
    match sites.first() {
        None => {
            bad.push("M2 has no subject -- no local call site in .githooks/pre-push".to_string())
        }
        Some((path, n, _, _)) => {
            let before = text_of(&copy, path);
            let mut lines: Vec<String> = before.split('\n').map(str::to_string).collect();
            let call = Re::new(r"(bash\s+\S*run-ci\.sh)", pyre::NONE);
            lines[n - 1] = sub_first(&call, &lines[n - 1], |whole| format!("{VAR}= {whole}"));
            let after = lines.join("\n");
            if after == before {
                bad.push("M2 changed nothing -- it is not a probe".to_string());
            } else {
                set_text(&mut copy, path, &after);
                let found = findings_or_error(&copy);
                if !found.iter().any(|f| f.contains("LOCAL caller arms")) {
                    bad.push(format!(
                        "M2: arming a hook did not go RED (findings={})",
                        py_str_list(&found)
                    ));
                }
                set_text(&mut copy, path, &before);
            }
        }
    }

    // M3: the consumer.
    let runci = format!("scripts/{RUNCI}");
    let before = text_of(&copy, &runci);
    set_text(&mut copy, &runci, &before.replace(VAR, "WZ_GONE"));
    let found = findings_or_error(&copy);
    if !found.iter().any(|f| f.contains("decoration")) {
        bad.push(format!(
            "M3: removing the consumer did not go RED (findings={})",
            py_str_list(&found)
        ));
    }
    bad
}

/// The fixture cases, in the selftest's order: the label, the switches and the needle a
/// finding must hold (none: the tree must be clean).
fn cases() -> Vec<(&'static str, Fixture, Option<&'static str>)> {
    let with = |f: fn(&mut Fixture)| {
        let mut kw = FIXTURE;
        f(&mut kw);
        kw
    };
    vec![
        ("workflow env arms every step", FIXTURE, None),
        (
            "job env arms its steps",
            with(|k| {
                k.wf = false;
                k.job = true;
            }),
            None,
        ),
        (
            "step env arms itself",
            with(|k| {
                k.wf = false;
                k.step = true;
            }),
            None,
        ),
        ("nothing arms -> RED", with(|k| k.wf = false), Some("UNSET")),
        (
            "a LOCAL caller that arms -> RED",
            with(|k| k.hook_armed = true),
            Some("LOCAL caller arms"),
        ),
        (
            "consumer gone -> RED",
            with(|k| k.consumer = false),
            Some("decoration"),
        ),
        (
            "no hosted call site -> RED",
            with(|k| k.with_step = false),
            Some("lost its subject"),
        ),
        (
            "a caller outside both dirs that never names it -> RED",
            with(|k| k.stray = Some("silent")),
            Some("never names"),
        ),
        (
            "the same caller, having removed it deliberately",
            with(|k| k.stray = Some("aware")),
            None,
        ),
        ("a Markdown code fence is not a caller", FIXTURE, None),
        (
            "...but an EXECUTABLE one is",
            with(|k| k.md_executable = true),
            Some("never names"),
        ),
    ]
}

/// The fixture half of the selftest: the failures it finds.
fn fixture_failures() -> Vec<String> {
    let mut bad = Vec::new();
    for (label, kw, needle) in cases() {
        let found = findings_or_error(&fixture(kw));
        match needle {
            None if !found.is_empty() => bad.push(format!(
                "{label}: expected clean, got {}",
                py_str_list(&found)
            )),
            Some(needle) if !found.iter().any(|f| f.contains(needle)) => bad.push(format!(
                "{label}: expected a finding matching {}, got {}",
                py_str(needle),
                py_str_list(&found)
            )),
            _ => {}
        }
    }
    let callers = local_callers(&fixture(FIXTURE)).unwrap_or_default();
    if callers.len() != 1 {
        let shown: Vec<String> = callers
            .iter()
            .map(|(f, n, t, a)| {
                let armed = if *a { "True" } else { "False" };
                format!("({}, {n}, {}, {armed})", py_str(f), py_str(t))
            })
            .collect();
        bad.push(format!(
            "a comment naming run-ci.sh was counted as a call site: [{}]",
            shown.join(", ")
        ));
    }
    bad
}

fn selftest_over(tree: Result<Files, String>) -> Report {
    let mut bad = fixture_failures();
    match tree {
        Ok(tree) => bad.extend(selftest_live(&tree)),
        Err(e) => bad.push(format!("the gate cannot read this tree: {e}")),
    }
    let mut report = Report::default();
    if !bad.is_empty() {
        report.err("  decline arming SELFTEST FAIL:");
        for b in bad {
            report.err(format!("    - {b}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  decline arming: selftest OK ({} fixture(s) -- three arming scopes, all three RED \
         directions, the missing consumer, an empty population, a comment that is not a call, \
         and a Markdown file that becomes one when it is made executable -- plus 3 mutation(s) \
         of this repository's own workflows and hooks)",
        cases().len()
    ));
    report
}

fn check_over(tree: Result<Files, String>) -> Report {
    let mut report = Report::default();
    match tree.and_then(|tree| check(&tree)) {
        Err(e) => {
            report.err(format!("  decline arming FAIL: {e}"));
            report.code = 2;
        }
        Ok((bad, _)) if !bad.is_empty() => {
            report.err("  decline arming FAIL:");
            for b in bad {
                report.err(format!("    - {b}"));
            }
            report.code = 1;
        }
        Ok((_, lines)) => {
            for line in lines {
                report.out(line);
            }
        }
    }
    report
}

/// The tree at `root`: the process's corpus when it is the context's root, else a corpus of
/// that work tree.
fn files_at(cx: &Context, root: &Path) -> Result<Files, String> {
    if root == cx.root() {
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        return Ok(Files::of_corpus(corpus, root));
    }
    let corpus = Corpus::work_tree(root).map_err(|e| e.to_string())?;
    Ok(Files::of_corpus(&corpus, root))
}

const USAGE: &str = "usage: decline_arming_gate.py [-h] (--check | --selftest) [--root ROOT]";

const HELP: &str = "usage: decline_arming_gate.py [-h] (--check | --selftest) [--root ROOT]\n\n\
                    R2276 (no register item) -- every HOSTED caller of `run-ci.sh` arms the\n\n\
                    options:\n  -h, --help   show this help message and exit\n  --check\n  \
                    --selftest\n  --root ROOT\n";

impl Gate for DeclineArming {
    fn python(&self) -> &'static str {
        "scripts/lib/decline_arming_gate.py"
    }

    fn check(&self, cx: &Context) -> Report {
        check_over(files_at(cx, cx.root()))
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest_over(files_at(cx, cx.root()))
    }

    /// The script's argparse: `--check` and `--selftest` in a required exclusive group, and
    /// `--root ROOT`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let usage = |message: String| Report::usage_error(USAGE, prog(self), &message);
        let options = ["--help", "--check", "--selftest", "--root"];
        let mut mode: Option<&str> = None;
        let mut root: PathBuf = cx.root().to_path_buf();
        let mut unknown: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < argv.len() {
            let arg = argv[i].as_str();
            let (flag, attached) = match arg.split_once('=') {
                Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
                _ => (arg, None),
            };
            let resolved: Vec<&str> = if flag == "-h" {
                vec!["--help"]
            } else if flag.starts_with("--") && flag.len() > 2 {
                match options.iter().find(|o| **o == flag) {
                    Some(exact) => vec![*exact],
                    None => options
                        .iter()
                        .copied()
                        .filter(|o| o.starts_with(flag))
                        .collect(),
                }
            } else {
                vec![]
            };
            match (resolved.as_slice(), attached) {
                ([], _) => unknown.push(arg),
                ([_, _, ..], _) => {
                    return usage(format!(
                        "ambiguous option: {flag} could match {}",
                        resolved.join(", ")
                    ))
                }
                (["--help"], None) => {
                    let mut report = Report::default();
                    report.stdout.push_str(HELP);
                    return report;
                }
                (["--root"], Some(value)) => root = PathBuf::from(value),
                (["--root"], None) => match argv.get(i + 1) {
                    Some(value) if !value.starts_with('-') => {
                        root = PathBuf::from(value);
                        i += 1;
                    }
                    _ => return usage("argument --root: expected one argument".to_string()),
                },
                ([name], Some(value)) => {
                    let name = if *name == "--help" { "-h/--help" } else { name };
                    return usage(format!(
                        "argument {name}: ignored explicit argument {}",
                        py_str(value)
                    ));
                }
                ([name], None) => match mode {
                    Some(other) if other != *name => {
                        return usage(format!(
                            "argument {name}: not allowed with argument {other}"
                        ))
                    }
                    _ => mode = Some(name),
                },
            }
            i += 1;
        }
        if mode.is_none() {
            return usage("one of the arguments --check --selftest is required".to_string());
        }
        if !unknown.is_empty() {
            return usage(format!("unrecognized arguments: {}", unknown.join(" ")));
        }
        let root = if root.is_absolute() {
            root
        } else {
            cx.root().join(root)
        };
        let tree = files_at(cx, &root);
        if mode == Some("--selftest") {
            selftest_over(tree)
        } else {
            check_over(tree)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cases, check, check_over, fixture, fixture_failures, local_callers, selftest_live,
        DeclineArming, Files, Node, FIXTURE,
    };
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;

    fn case(label: &str) {
        let (_, kw, needle) = cases().into_iter().find(|c| c.0 == label).unwrap();
        let found = match check(&fixture(kw)) {
            Ok((found, _)) => found,
            Err(e) => vec![format!("GateError: {e}")],
        };
        match needle {
            None => assert!(found.is_empty(), "{label}: {found:?}"),
            Some(needle) => assert!(
                found.iter().any(|f| f.contains(needle)),
                "{label}: {found:?}"
            ),
        }
    }

    #[test]
    fn decline_arming_gate_a_workflow_env_arms_every_step() {
        case("workflow env arms every step");
    }

    #[test]
    fn decline_arming_gate_a_job_env_arms_its_steps() {
        case("job env arms its steps");
    }

    #[test]
    fn decline_arming_gate_a_step_env_arms_itself() {
        case("step env arms itself");
    }

    #[test]
    fn decline_arming_gate_refuses_an_unarmed_step() {
        case("nothing arms -> RED");
    }

    #[test]
    fn decline_arming_gate_refuses_an_armed_hook() {
        case("a LOCAL caller that arms -> RED");
    }

    #[test]
    fn decline_arming_gate_refuses_a_missing_consumer() {
        case("consumer gone -> RED");
    }

    #[test]
    fn decline_arming_gate_refuses_an_empty_hosted_side() {
        case("no hosted call site -> RED");
    }

    #[test]
    fn decline_arming_gate_refuses_a_silent_stray_caller_and_accepts_an_aware_one() {
        case("a caller outside both dirs that never names it -> RED");
        case("the same caller, having removed it deliberately");
    }

    #[test]
    fn decline_arming_gate_reads_markdown_only_when_it_is_executable() {
        case("a Markdown code fence is not a caller");
        case("...but an EXECUTABLE one is");
    }

    #[test]
    fn decline_arming_gate_fixtures_hold_and_a_comment_is_no_call() {
        assert_eq!(fixture_failures(), Vec::<String>::new());
        assert_eq!(local_callers(&fixture(FIXTURE)).unwrap().len(), 1);
    }

    /// A tree shaped like this repository's caller surface: each mutation of the live half
    /// goes red on it.
    #[test]
    fn decline_arming_gate_live_mutations_go_red_on_a_tree_like_the_real_one() {
        let tree = Files {
            root: PathBuf::from("/repo"),
            files: vec![
                Node::new(
                    ".github/workflows/ci.yml",
                    false,
                    "on: push\nenv:\n  WZ_DECLINED_EXPECT: \"\"\njobs:\n  a:\n    steps:\n      \
                     - run: bash scripts/run-ci.sh --layer A\n",
                ),
                Node::new(
                    ".githooks/pre-push",
                    true,
                    "#!/bin/sh\n# scripts/run-ci.sh in prose\nif ! bash scripts/run-ci.sh \
                     --layer B; then exit 1; fi\n",
                ),
                Node::new(
                    "scripts/run-ci.sh",
                    true,
                    "#!/bin/bash\n: \"${WZ_DECLINED_EXPECT-}\"\n",
                ),
            ],
        };
        assert_eq!(selftest_live(&tree), Vec::<String>::new());
        let report = check_over(Ok(tree));
        assert_eq!(
            report.stdout,
            "  decline arming: OK (1 hosted call site(s) in 1 workflow(s) armed, 1 local call \
             site(s) deliberately not, 0 other executable caller(s) naming WZ_DECLINED_EXPECT, \
             consumer present)\n"
        );
    }

    #[test]
    fn decline_arming_gate_mirrors_its_argparse() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let none = DeclineArming.main(&cx, &argv(&[]));
        assert_eq!(none.code, 2);
        assert!(none
            .stderr
            .ends_with("error: one of the arguments --check --selftest is required\n"));
        let both = DeclineArming.main(&cx, &argv(&["--check", "--sel"]));
        assert!(both
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --check\n"));
        let help = DeclineArming.main(&cx, &argv(&["-h"]));
        assert_eq!(help.code, 0);
        assert!(help.stdout.contains("  --root ROOT\n"));
    }
}
