// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `sce-codegen-spawn-lint`: the code generator is spawned through its door, one per language,
//! and nowhere else; the two doors look for the same warning text, and that text is still the
//! generator's where its source is checked out.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! sce_codegen_spawn_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! `sce-codegen` is spawned through its door and nowhere else, so each spawn names its workspace,
//! its templates and its schemas. The doors are `SceCodegen` in
//! `crates/wz-codegen-build/src/spawn.rs` and `sce_codegen_spawn()` in
//! `scripts/lib/sce-codegen-oracle.sh`; both refuse a run whose XSD validation did not happen, and
//! the text they look for is held to be the same in both and, where the SCE checkout is present, to
//! be what the generator prints. A spawn of `sce-codegen` in a tracked file outside the doors,
//! comments left out, is a finding.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's files under the script's six roots (tracked, and
//!    untracked but not ignored), where the script lists them with `git ls-files`; each is read
//!    from the corpus with invalid bytes replaced and line ends made universal, as
//!    `read_text(errors="replace")` reads them.
//! 2. The generator's source is read from the SCE submodule's corpus when it is checked out.
//! 3. A Python file's string tokens are `wz_corpus::pytok`'s (CPython 3.12's tokenizer), each
//!    token's text cut from the file at its span, so the value is the token as written, as
//!    `tokenize` gives it; a file that tokenizer refuses yields no string, as the script's does.
//! 4. The selftest's trees are corpora in memory, where the script writes them to a temporary
//!    directory, and its exemption list is an argument, where the script edits the module's.
//! 5. A corpus that cannot be read ends with its error on stderr, exit 1, where the script dies
//!    with a traceback.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::pytok::{self, Tok};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the checkout of vendor/sce"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// Paths whose spawns are the door; one ending in `/` is a directory prefix.
pub const DOORS: [&str; 2] = [
    "crates/wz-codegen-build/",
    "scripts/lib/sce-codegen-oracle.sh",
];
pub const RUST_DOOR: &str = "crates/wz-codegen-build/src/spawn.rs";
pub const SHELL_DOOR: &str = "scripts/lib/sce-codegen-oracle.sh";
/// Where SCE prints the warning the doors look for.
pub const SCE_WARNING_SOURCE: &str = "vendor/sce/sce-build/src/forge/xsd_validator.rs";
const SCE_SUBMODULE: &str = "vendor/sce";

/// `(file, line substring or none for the whole file, reason)`.
pub type Exemption = (&'static str, Option<&'static str>, &'static str);

pub const EXEMPT: &[Exemption] = &[];

/// The fewest files the population may hold before the lint refuses to grade.
pub const POPULATION_FLOOR: usize = 1000;

pub const LOCATIONS: [&str; 3] = ["--workspace-root", "SCE_TEMPLATE_DIR", "SCE_SCHEMAS_DIR"];
const SUBCOMMANDS: &str = "generate|check|orchestrate|generate-integration|read-metadata";
const BIN_PATH: &str = r#"(?:[^\"'\s]*/)?sce-codegen(?:\{\})?(?:\.exe)?"#;
/// The roots `population` lists.
const ROOTS: [&str; 6] = [
    "scripts",
    "crates",
    "xtask",
    "deploy",
    ".github",
    ".githooks",
];

fn locations_alternation() -> String {
    LOCATIONS
        .iter()
        .map(|x| pyre::escape(x))
        .collect::<Vec<_>>()
        .join("|")
}

static RS_BINARY_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!("\"{BIN_PATH}\""), pyre::NONE));
static RS_LOCATOR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blocate_sce_codegen\s*\(", pyre::NONE));
static RS_ESCAPE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Command::new\(\s*&?[\w.]*\.binary\(\)\s*\)", pyre::NONE));
static RS_LOCATION_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!("\"(?:{})\"", locations_alternation()), pyre::NONE));
static SH_INVOKE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(
            r#"(?:sce-codegen|\$\{{?[A-Za-z_]*SCE_CODEGEN[A-Za-z0-9_]*\}}?)[\"']?\s+(?:(?:{SUBCOMMANDS})\b|--[a-z])"#
        ),
        pyre::NONE,
    )
});
/// Cargo building the generator, `--bin sce-codegen` naming the binary target it makes: a build
/// spawns nothing, so the name is taken out of the command before the spawn is looked for, and a
/// spawn chained after the build on the same line is still read.
static SH_BUILD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bcargo\s+(?:\+\S+\s+)?build\b[^;&|]*?--bin[\s=]+sce-codegen\b",
        pyre::NONE,
    )
});
static SH_LOCATION_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&locations_alternation(), pyre::NONE));
static PY_BINARY_RE: LazyLock<Re> = LazyLock::new(|| Re::new(&format!("^{BIN_PATH}$"), pyre::NONE));
static PY_ARG_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^(?:(?:{SUBCOMMANDS})|--[a-z][\w-]*)$"),
        pyre::NONE,
    )
});
static RUST_MARKER_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"pub const XSD_NOT_VALIDATED: &str = "([^"]+)";"#,
        pyre::NONE,
    )
});
static SHELL_MARKER_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^WZ_SCE_XSD_NOT_VALIDATED="([^"]+)"$"#, pyre::M));
static SHELL_SPAWN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^sce_codegen_spawn\(\) \{", pyre::M));

pub fn is_door(rel: &str) -> bool {
    DOORS.iter().any(|d| {
        if d.ends_with('/') {
            rel.starts_with(d)
        } else {
            rel == *d
        }
    })
}

pub fn is_shell(rel: &str) -> bool {
    rel.ends_with(".sh")
        || rel.ends_with(".yml")
        || rel.ends_with(".yaml")
        || rel.starts_with(".githooks/")
}

fn rust_code_lines(text: &str) -> Vec<(usize, &str)> {
    py::splitlines(text)
        .into_iter()
        .enumerate()
        .filter(|(_, line)| {
            let s = py::lstrip(line);
            !(s.starts_with("//") || s.starts_with("/*") || s.starts_with('*'))
        })
        .map(|(i, line)| (i + 1, line))
        .collect()
}

/// Code lines with backslash continuations joined, numbered by their first line.
fn shell_code_lines(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (i, line) in py::splitlines(text).into_iter().enumerate() {
        let mut joined = match pending.take() {
            None => {
                if py::lstrip(line).starts_with('#') {
                    continue;
                }
                (i + 1, line.to_string())
            }
            Some((n, before)) => (n, format!("{before} {}", py::strip(line))),
        };
        if joined.1.ends_with('\\') {
            joined.1.pop();
            pending = Some(joined);
            continue;
        }
        out.push(joined);
    }
    out.extend(pending);
    out
}

/// Byte offset of each line's start, lines split at `\n`.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

/// Every plain string token's value as written, with its line; nothing for a file the
/// tokenizer refuses.
fn python_strings(text: &str) -> Vec<(usize, String)> {
    let Ok(tokens) = pytok::tokenize(text) else {
        return Vec::new();
    };
    let starts = line_starts(text);
    let at = |line: u32, col: u32| -> Option<usize> {
        let start = *starts.get(line.checked_sub(1)? as usize)?;
        Some(start + col as usize)
    };
    let mut out = Vec::new();
    for token in tokens {
        if !matches!(token.tok, Tok::Str { .. }) {
            continue;
        }
        let span = token.span;
        let (Some(from), Some(to)) = (at(span.line, span.col), at(span.end_line, span.end_col))
        else {
            continue;
        };
        let Some(written) = text.get(from..to) else {
            continue;
        };
        let body = written.trim_start_matches(|c: char| "rbufRBUF".contains(c));
        for q in ["\"\"\"", "'''", "\"", "'"] {
            if body.starts_with(q) && body.ends_with(q) && body.len() >= 2 * q.len() {
                out.push((
                    span.line as usize,
                    body[q.len()..body.len() - q.len()].to_string(),
                ));
                break;
            }
        }
    }
    out
}

/// Every place in one file that spawns the generator past the doors.
pub fn findings_in(rel: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    if rel.ends_with(".rs") {
        for (n, line) in rust_code_lines(text) {
            if RS_BINARY_RE.is_match(line)
                || RS_LOCATOR_RE.is_match(line)
                || RS_ESCAPE_RE.is_match(line)
                || RS_LOCATION_RE.is_match(line)
            {
                found.push(format!("{rel}:{n}: {}", py::strip(line)));
            }
        }
    } else if rel.ends_with(".py") {
        let strings = python_strings(text);
        for (i, (n, value)) in strings.iter().enumerate() {
            let argv = PY_BINARY_RE.match_(value).is_some()
                && strings
                    .get(i + 1)
                    .is_some_and(|(_, next)| PY_ARG_RE.match_(next).is_some());
            if argv || LOCATIONS.contains(&value.as_str()) {
                found.push(format!("{rel}:{n}: {}", py::py_repr_str(value)));
            }
        }
    } else if is_shell(rel) {
        for (n, line) in shell_code_lines(text) {
            let unbuilt = SH_BUILD_RE.sub_str(&line, "cargo build");
            if SH_INVOKE_RE.is_match(&unbuilt) || SH_LOCATION_RE.is_match(&unbuilt) {
                found.push(format!("{rel}:{n}: {}", py::strip(&line)));
            }
        }
    }
    found
}

fn excuse(exempt: &[Exemption], rel: &str, finding: &str) -> Option<usize> {
    exempt
        .iter()
        .position(|&(file, part, _)| file == rel && part.is_none_or(|p| finding.contains(p)))
}

/// A file as `read_text(errors="replace")` reads it.
fn read_text(corpus: &Corpus, rel: &str) -> Result<Option<String>, String> {
    let Some(file) = corpus.file(rel) else {
        return Ok(None);
    };
    let bytes = file.bytes().map_err(|e| e.to_string())?;
    Ok(Some(py::universal_newlines(&py::decode_replace(bytes))))
}

/// The tree a run reads: the checkout, and the SCE submodule when it is checked out.
pub struct Tree<'t> {
    pub root: &'t Corpus,
    pub sce: Option<&'t Corpus>,
}

/// `door_findings`: the doors exist, carry one warning text, and that text is still the
/// generator's; the notice of an absent SCE checkout goes to `report`.
fn door_findings(tree: &Tree, report: &mut Report) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let Some(rust) = read_text(tree.root, RUST_DOOR)? else {
        return Ok(vec![format!("the Rust door {RUST_DOOR} is missing")]);
    };
    let Some(shell) = read_text(tree.root, SHELL_DOOR)? else {
        return Ok(vec![format!("the shell door {SHELL_DOOR} is missing")]);
    };
    if !rust.contains("pub struct SceCodegen") {
        problems.push(format!(
            "{RUST_DOOR} no longer defines `pub struct SceCodegen`"
        ));
    }
    if !SHELL_SPAWN_RE.is_match(&shell) {
        problems.push(format!(
            "{SHELL_DOOR} no longer defines sce_codegen_spawn()"
        ));
    }
    let rust_marker = RUST_MARKER_RE.search(&rust).map(|m| m.g(1).to_string());
    let shell_marker = SHELL_MARKER_RE.search(&shell).map(|m| m.g(1).to_string());
    if rust_marker.is_none() {
        problems.push(format!(
            "{RUST_DOOR} no longer states XSD_NOT_VALIDATED as a literal"
        ));
    }
    if shell_marker.is_none() {
        problems.push(format!(
            "{SHELL_DOOR} no longer states WZ_SCE_XSD_NOT_VALIDATED as a literal"
        ));
    }
    if let (Some(r), Some(s)) = (&rust_marker, &shell_marker) {
        if r != s {
            problems.push(format!(
                "the doors look for different warnings: {} (Rust) and {} (shell)",
                py::py_repr_str(r),
                py::py_repr_str(s)
            ));
        }
    }
    if let Some(marker) = &rust_marker {
        let below = &SCE_WARNING_SOURCE[SCE_SUBMODULE.len() + 1..];
        match tree
            .sce
            .map(|sce| read_text(sce, below))
            .transpose()?
            .flatten()
        {
            Some(source) => {
                if !source.contains(marker.as_str()) {
                    problems.push(format!(
                        "{SCE_WARNING_SOURCE} no longer prints {}; both doors would stop \
                         catching an unvalidated run",
                        py::py_repr_str(marker)
                    ));
                }
            }
            None => report.out(format!(
                "  sce-codegen-spawn-lint: {SCE_WARNING_SOURCE} is not checked out; the warning \
                 text was not compared with the generator's"
            )),
        }
    }
    Ok(problems)
}

/// `population`: the files under the six roots the lint reads, `crates/target` left out.
pub fn population(corpus: &Corpus) -> Vec<String> {
    corpus
        .files_in(&ROOTS.map(|root| format!("{root}/**")))
        .map(|f| f.path())
        .filter(|rel| {
            ROOTS
                .iter()
                .any(|r| rel == r || rel.strip_prefix(r).is_some_and(|t| t.starts_with('/')))
        })
        .filter(|rel| {
            !rel.starts_with("crates/target")
                && (rel.ends_with(".rs") || rel.ends_with(".py") || is_shell(rel))
        })
        .map(str::to_string)
        .collect()
}

/// `run`: what it prints, into `report`, and its exit code.
pub fn run(
    tree: &Tree,
    files: &[String],
    floor: usize,
    exempt: &[Exemption],
    report: &mut Report,
) -> Result<u8, String> {
    if files.len() < floor {
        report.out(format!(
            "sce-codegen-spawn-lint: FAIL -- {} file(s) read, under the floor of {floor}; a lint \
             that read nothing must not pass",
            files.len()
        ));
        return Ok(1);
    }
    let mut violations = Vec::new();
    let mut used = BTreeSet::new();
    for rel in files {
        if is_door(rel) {
            continue;
        }
        let Some(text) = read_text(tree.root, rel)? else {
            continue;
        };
        for finding in findings_in(rel, &text) {
            match excuse(exempt, rel, &finding) {
                Some(i) => {
                    used.insert(i);
                }
                None => violations.push(finding),
            }
        }
    }
    let stale: Vec<String> = exempt
        .iter()
        .enumerate()
        .filter(|(i, _)| !used.contains(i))
        .map(|(_, &(file, part, _))| match part {
            None => file.to_string(),
            Some(part) => format!("{file} ({})", py::py_repr_str(part)),
        })
        .collect();
    let doors = door_findings(tree, report)?;
    if !violations.is_empty() || !stale.is_empty() || !doors.is_empty() {
        for v in &violations {
            report.out(format!("  sce-codegen-spawn-lint: {v}"));
        }
        if !violations.is_empty() {
            report.out(format!(
                "sce-codegen-spawn-lint: FAIL -- {} spawn(s) of sce-codegen past its doors. Run \
                 it through wz_codegen_build::SceCodegen (Rust) or sce_codegen_spawn (shell, \
                 scripts/lib/sce-codegen-oracle.sh), which name the workspace, templates and \
                 schemas and refuse a run that did not validate",
                violations.len()
            ));
        }
        for rel in &stale {
            report.out(format!(
                "sce-codegen-spawn-lint: FAIL -- the exemption of {rel} excuses nothing; remove it"
            ));
        }
        for p in &doors {
            report.out(format!("sce-codegen-spawn-lint: FAIL -- {p}"));
        }
        return Ok(1);
    }
    report.out(format!(
        "  sce-codegen-spawn-lint: {} file(s) read, 0 spawn of sce-codegen past its doors, {} \
         exemption(s) each still excusing a use",
        files.len(),
        exempt.len()
    ));
    Ok(0)
}

fn check_into(cx: &Context, report: &mut Report) -> Result<u8, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let sce = corpus.submodule(SCE_SUBMODULE).map_err(|e| e.to_string())?;
    let tree = Tree {
        root: corpus,
        sce: sce.as_deref(),
    };
    run(&tree, &population(corpus), POPULATION_FLOOR, EXEMPT, report)
}

fn check(cx: &Context) -> Report {
    let mut report = Report::default();
    match check_into(cx, &mut report) {
        Ok(code) => report.code = code,
        Err(e) => {
            report.err(e);
            report.code = 1;
        }
    }
    report
}

pub const RUST_DOOR_FIXTURE: &str = "pub struct SceCodegen {}\n\
pub const XSD_NOT_VALIDATED: &str = \"XSD schema validation did not run\";\n";
pub const SHELL_DOOR_FIXTURE: &str = "WZ_SCE_XSD_NOT_VALIDATED=\"XSD schema validation did not \
run\"\nsce_codegen_spawn() {\n    :\n}\n";
pub const SCE_WARNING_FIXTURE: &str =
    "eprintln!(\"warning: XSD schema validation did not run -- {}\");\n";

/// The selftest's spawns the lint must catch.
fn bad() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "a.rs",
            concat!("let bin = dir.join(\"target/release/sce-", "codegen\");\n"),
        ),
        (
            "b.rs",
            "let bin = release.join(format!(\"sce-codegen{}\", EXE_SUFFIX));\n",
        ),
        (
            "c.rs",
            "let bin = wz_codegen_build::locate_sce_codegen(&ws);\n",
        ),
        ("d.rs", "cmd.arg(\"--workspace-root\").arg(&ws);\n"),
        ("e.rs", "cmd.env(\"SCE_SCHEMAS_DIR\", &schemas);\n"),
        (
            "f.rs",
            "let out = Command::new(codegen.binary()).output();\n",
        ),
        ("g.sh", "\"$SCE_CODEGEN\" generate --language rust \"$x\"\n"),
        (
            "h.sh",
            "\"$SCE_CODEGEN\" \\\n    generate \\\n    --language c11\n",
        ),
        (
            "i.sh",
            concat!(
                "vendor/sce/target/release/sce-",
                "codegen --workspace-root x generate\n"
            ),
        ),
        (
            "j.sh",
            concat!(
                "export SCE_TEMPLATE_DIR=\"$ROOT/vendor/sce/tools/",
                "codegen/templates\"\n"
            ),
        ),
        (
            "k.yml",
            concat!(
                "      - run: ${WZ_SCE_CODEGEN_BIN} check sources/a.",
                "scxml\n"
            ),
        ),
        (
            "l.py",
            concat!(
                "subprocess.run([\"vendor/sce/target/release/sce-",
                "codegen\", \"generate\", p])\n"
            ),
        ),
        ("m.py", "env[\"SCE_SCHEMAS_DIR\"] = str(schemas)\n"),
        (
            "n.sh",
            "cargo build --bin sce-codegen && sce-codegen generate --language rust x\n",
        ),
        (
            "o.sh",
            "cargo run --bin sce-codegen -- --workspace-root x generate\n",
        ),
    ]
}

const BAD_SH: &str = "\"$SCE_CODEGEN\" generate --language rust \"$x\"\n";

const GOOD_SH: &str = concat!(
    "# \"$SCE_CODEGEN\" generate --workspace-root x\n",
    "sce_codegen_spawn \"$SCE_CODEGEN\" \"$ROOT/vendor/sce\" \"$err\" \\\n",
    "    generate --language rust\n",
    "cargo build --release --features cli --bin sce-codegen\n",
    "cargo build --release -p sce-build --features cli --bin sce-codegen \\\n",
    "    --config profile.release.lto=false 9>&-\n",
    "echo \"verify-codegen: sce-codegen is not the pinned build.\" >&2\n",
    "if [[ ! -x \"$WZ_SCE_CODEGEN_BIN\" ]]; then :; fi\n",
);

/// The selftest's uses the lint must spare.
fn good() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "a.rs",
            concat!(
                "// let bin = dir.join(\"target/release/sce-",
                "codegen\");\n",
                "panic!(\"sce-codegen generate for {stem}: {refusal}\");\n",
                "let codegen = wz_codegen_build::SceCodegen::locate(&ws);\n",
                "println!(\"cargo:rerun-if-changed={}\", codegen.binary().display());\n",
                "let child = Command::new(zenohd_binary()).spawn();\n",
            ),
        ),
        ("b.sh", GOOD_SH),
        ("c.yml", "      - name: Build sce-codegen (vendor/sce)\n"),
        (
            "d.py",
            concat!(
                "\"\"\"Runs `sce-codegen generate` with SCE_SCHEMAS_DIR named.\"\"\"\n",
                "OWNERS = {\"SCE_FIXTURE_ROOT\": (\"foreign\", \"sce-codegen\", (\"x.",
                "py\",))}\n",
                "EDGE = \"wz-ap-demo-app:sce-codegen\"\n",
            ),
        ),
    ]
}

/// A tree of the two doors and the selftest's two shell files.
fn door_tree(rust: &str, shell: &str) -> Corpus {
    Corpus::in_memory([
        (RUST_DOOR, rust),
        (SHELL_DOOR, shell),
        ("ok.sh", GOOD_SH),
        ("bad.sh", BAD_SH),
    ])
}

/// The SCE submodule, holding the generator's source.
fn sce_tree(text: &str) -> Corpus {
    let below = &SCE_WARNING_SOURCE[SCE_SUBMODULE.len() + 1..];
    Corpus::in_memory([(below, text)])
}

/// A run of the selftest: its files, floor and exemptions, the exit code it wants, and what a
/// different one means.
type RunRow = (
    &'static [&'static str],
    usize,
    &'static [Exemption],
    u8,
    &'static str,
);

const RUN_ROWS: [RunRow; 7] = [
    (
        &["ok.sh"],
        2,
        EXEMPT,
        1,
        "a population under the floor passed",
    ),
    (&["ok.sh"], 1, &[], 0, "a clean population failed"),
    (&["ok.sh", "bad.sh"], 1, &[], 1, "a direct spawn passed"),
    (
        &["ok.sh", RUST_DOOR, SHELL_DOOR],
        1,
        &[],
        0,
        "a door's own spawn was refused",
    ),
    (
        &["ok.sh"],
        1,
        &[("ok.sh", None, "a test exemption")],
        1,
        "an exemption that excuses nothing passed",
    ),
    (
        &["ok.sh", "bad.sh"],
        1,
        &[("bad.sh", Some("generate"), "a line-scoped test exemption")],
        0,
        "a line exemption did not excuse",
    ),
    (
        &["ok.sh", "bad.sh"],
        1,
        &[(
            "bad.sh",
            Some("something else"),
            "an exemption for another line",
        )],
        1,
        "a line exemption excused all",
    ),
];

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    let mut expect = |report: &mut Report, ok: bool, what: String| {
        if !ok {
            failures += 1;
            report.out(format!("sce-codegen-spawn-lint selftest FAIL: {what}"));
        }
    };
    for (rel, text) in bad() {
        expect(
            &mut report,
            !findings_in(rel, text).is_empty(),
            format!("{rel} {} was not caught", py::py_repr_str(py::strip(text))),
        );
    }
    for (rel, text) in good() {
        let found = findings_in(rel, text);
        expect(
            &mut report,
            found.is_empty(),
            format!("{rel} {} was caught", py_str_list(&found)),
        );
    }
    expect(
        &mut report,
        is_door(concat!(
            "crates/wz-codegen-build/tests/system/files/provenance.",
            "rs"
        )),
        "the door crate's tests".to_string(),
    );
    expect(
        &mut report,
        is_door(SHELL_DOOR),
        "the shell door".to_string(),
    );
    expect(
        &mut report,
        !is_door(concat!("crates/wz-codegen-builder/src/lib.", "rs")),
        "a crate named like the door".to_string(),
    );
    expect(
        &mut report,
        !is_door(concat!("scripts/verify-codegen.", "sh")),
        "a consumer of the shell door".to_string(),
    );

    let sound = door_tree(RUST_DOOR_FIXTURE, SHELL_DOOR_FIXTURE);
    let sce = sce_tree(SCE_WARNING_FIXTURE);
    let skipped = sce_tree(&SCE_WARNING_FIXTURE.replace("did not run", "was skipped"));
    let other_words = door_tree(
        RUST_DOOR_FIXTURE,
        &SHELL_DOOR_FIXTURE.replace("did not run", "was skipped"),
    );
    let no_spawn = door_tree(RUST_DOOR_FIXTURE, "sce_codegen_run() {\n    :\n}\n");
    let no_struct = door_tree(
        &RUST_DOOR_FIXTURE.replace("SceCodegen", "Codegen"),
        SHELL_DOOR_FIXTURE,
    );
    let cases: [(Tree, bool, &str); 6] = [
        (
            Tree {
                root: &sound,
                sce: Some(&sce),
            },
            false,
            "sound doors were refused",
        ),
        (
            Tree {
                root: &sound,
                sce: None,
            },
            false,
            "an absent SCE checkout was refused",
        ),
        (
            Tree {
                root: &other_words,
                sce: Some(&sce),
            },
            true,
            "two doors looking for different words passed",
        ),
        (
            Tree {
                root: &sound,
                sce: Some(&skipped),
            },
            true,
            "a generator that changed its words passed",
        ),
        (
            Tree {
                root: &no_spawn,
                sce: Some(&sce),
            },
            true,
            "a shell door with no spawn function passed",
        ),
        (
            Tree {
                root: &no_struct,
                sce: None,
            },
            true,
            "a Rust door with no SceCodegen passed",
        ),
    ];
    for (n, (tree, refused, what)) in cases.iter().enumerate() {
        let found = door_findings(tree, &mut report).unwrap_or_default();
        let what = if n == 0 {
            // The script's message reads the doors a second time, and that read prints what
            // the first one prints.
            let again = door_findings(tree, &mut report).unwrap_or_default();
            format!("{what}: {}", py_str_list(&again))
        } else {
            what.to_string()
        };
        expect(&mut report, found.is_empty() != *refused, what);
    }

    let tree = Tree {
        root: &sound,
        sce: Some(&sce),
    };
    for (files, floor, exempt, want, what) in RUN_ROWS {
        let files: Vec<String> = files.iter().map(|s| s.to_string()).collect();
        let got = run(&tree, &files, floor, exempt, &mut report).unwrap_or(2);
        expect(&mut report, got == want, what.to_string());
    }
    if failures > 0 {
        report.code = 1;
        return report;
    }
    report.out("sce-codegen-spawn-lint selftest: ok");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SceCodegenSpawnLint;

/// The gate.
pub struct SceCodegenSpawnLint;

impl Gate for SceCodegenSpawnLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify sce_codegen_spawn_lint")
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
        if argv == ["--selftest"] {
            return selftest();
        }
        if !argv.is_empty() {
            let mut report = Report::default();
            report.err("usage: wz-verify sce_codegen_spawn_lint [--selftest]");
            report.code = 2;
            return report;
        }
        check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "sce_codegen_spawn_lint");
    }

    const NOTICE: &str = "the warning text was not compared with the generator's";

    #[test]
    fn sce_codegen_spawn_lint_selftest_holds() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert!(lines[0].ends_with(NOTICE) && lines[1].ends_with(NOTICE));
        assert_eq!(
            lines[2],
            "sce-codegen-spawn-lint: FAIL -- 1 file(s) read, under the floor of 2; a lint that \
             read nothing must not pass"
        );
        assert_eq!(
            lines[3],
            "  sce-codegen-spawn-lint: 1 file(s) read, 0 spawn of sce-codegen past its doors, 0 \
             exemption(s) each still excusing a use"
        );
        assert_eq!(lines.last(), Some(&"sce-codegen-spawn-lint selftest: ok"));
        assert_eq!(lines.iter().filter(|l| l.ends_with(NOTICE)).count(), 2);
    }

    #[test]
    fn sce_codegen_spawn_lint_catches_every_spawn_and_spares_every_use() {
        for (rel, text) in bad() {
            assert!(!findings_in(rel, text).is_empty(), "{rel}");
        }
        for (rel, text) in good() {
            assert_eq!(findings_in(rel, text), Vec::<String>::new(), "{rel}");
        }
    }

    #[test]
    fn sce_codegen_spawn_lint_words_each_finding_as_the_script_does() {
        assert_eq!(
            findings_in(
                "h.sh",
                "\"$SCE_CODEGEN\" \\\n    generate \\\n    --language c11\n"
            ),
            ["h.sh:1: \"$SCE_CODEGEN\"  generate  --language c11"]
        );
        assert_eq!(
            findings_in("m.py", "x = 1\nenv[\"SCE_SCHEMAS_DIR\"] = str(schemas)\n"),
            ["m.py:2: 'SCE_SCHEMAS_DIR'"]
        );
        assert_eq!(
            findings_in(
                "t.py",
                "x = r'--workspace-root'\ny = b\"SCE_TEMPLATE_DIR\"\n"
            ),
            ["t.py:1: '--workspace-root'", "t.py:2: 'SCE_TEMPLATE_DIR'"]
        );
        // An escape stays as written: the token's text, not its value.
        assert!(findings_in("e.py", "x = \"SCE_\\x53CHEMAS_DIR\"\n").is_empty());
        // An f-string is no plain string token.
        assert!(findings_in("f.py", "x = f\"SCE_SCHEMAS_DIR\"\n").is_empty());
        // A file the tokenizer refuses yields nothing.
        assert!(findings_in("u.py", "x = 'SCE_SCHEMAS_DIR'\ny = (\n").is_empty());
        assert_eq!(
            findings_in(
                "d.rs",
                "  // \"--workspace-root\"\n  cmd.arg(\"--workspace-root\");\n"
            ),
            [concat!("d.", "rs:2: cmd.arg(\"--workspace-root\");")]
        );
    }

    #[test]
    fn sce_codegen_spawn_lint_reports_a_direct_spawn_and_a_stale_exemption() {
        let root = door_tree(RUST_DOOR_FIXTURE, SHELL_DOOR_FIXTURE);
        let sce = sce_tree(SCE_WARNING_FIXTURE);
        let tree = Tree {
            root: &root,
            sce: Some(&sce),
        };
        let files = ["ok.sh".to_string(), "bad.sh".to_string()];
        let mut report = Report::default();
        let code = run(
            &tree,
            &files,
            1,
            &[("bad.sh", Some("something else"), "x")],
            &mut report,
        )
        .expect("reads");
        assert_eq!(code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "  sce-codegen-spawn-lint: bad.sh:1: \"$SCE_CODEGEN\" generate --language rust \"$x\""
        );
        assert!(lines[1].starts_with("sce-codegen-spawn-lint: FAIL -- 1 spawn(s) of sce-codegen"));
        assert_eq!(
            lines[2],
            "sce-codegen-spawn-lint: FAIL -- the exemption of bad.sh ('something else') excuses \
             nothing; remove it"
        );
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn sce_codegen_spawn_lint_names_a_missing_door() {
        let empty = Corpus::in_memory(Vec::<(String, String)>::new());
        let mut report = Report::default();
        let found = door_findings(
            &Tree {
                root: &empty,
                sce: None,
            },
            &mut report,
        )
        .expect("reads");
        assert_eq!(found, [format!("the Rust door {RUST_DOOR} is missing")]);
        assert!(report.stdout.is_empty());
    }

    #[test]
    fn sce_codegen_spawn_lint_reads_its_six_roots() {
        let tree = Corpus::in_memory([
            (concat!(".githooks/pre-", "push"), ""),
            (concat!("crates/a/src/lib.", "rs"), ""),
            (concat!("crates/target/x.", "rs"), ""),
            (concat!("docs/a.", "sh"), ""),
            (concat!("scripts/a.", "md"), ""),
            (concat!("scriptsx/a.", "sh"), ""),
        ]);
        assert_eq!(
            population(&tree),
            [
                concat!(".githooks/pre-", "push"),
                concat!("crates/a/src/lib.", "rs"),
            ]
        );
    }

    #[test]
    fn sce_codegen_spawn_lint_states_its_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify sce_codegen_spawn_lint [--selftest]\n"
        );
        assert!(report.stdout.is_empty());
    }
}
