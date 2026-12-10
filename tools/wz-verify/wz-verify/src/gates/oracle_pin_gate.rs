// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `oracle-pin-gate`: every zenohd oracle this tree builds answers with the pinned version.
//!
//! `scripts/run-ci.sh` and CI run this gate as `scripts/wz-verify.sh oracle_pin_gate`, in place of
//! its script. The script stays for the modules that import it (`scripts/formal/upstream_traces`,
//! `ensure_zenohd_at_pin`, `oracle_store`), until they are ported.
//!
//! The port of `scripts/lib/oracle_pin_gate.py`, whose docstring states the defect, why the
//! version is the binary's own answer, the derived population (the `INSTALL_DIR=` assignments of
//! `scripts/build-zenohd.sh`) and the four classes. Like the script, it runs each oracle's
//! `--version` (a read-only call), and reads the oracles where the artifact root puts them.
//!
//! Differences:
//! 1. The build script is read through the corpus (its tracked or untracked text), where the
//!    script reads the disk.
//! 2. Whether a binary may be executed is read from its mode bits (any of `0o111`), where the
//!    script asks `os.access(X_OK)` for the user running it; the two agree for root and for a
//!    binary the user owns. Off unix every present binary is taken as executable.
//! 3. A spawn refused with `ETXTBSY` is tried again for up to a second: a test process forks
//!    from several threads, and a sibling's fork can hold a just-written stub open for a moment.
//!    The script runs in one thread and never meets it.
//! 4. Output a binary prints that is not UTF-8 is read with its invalid bytes replaced, where the
//!    script stops on a `UnicodeDecodeError`; a `zenoh` package version in the metadata that is
//!    not a string (a number, a list) is read as absent, where the script reads `str()` of a
//!    truthy one.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::scratch::TempDir;
use wz_corpus::trace::Outside;
use wz_corpus::{Corpus, Tracer};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::artifact_root;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/build-zenohd.sh"],
    env: &["WZ_ARTIFACT_ROOT"],
    outside: &[
        "the location of the tree",
        "the selftest's own oracles",
        "the zenohd oracles under the artifact root",
    ],
};

const BUILD_SCRIPT: &str = "scripts/build-zenohd.sh";

static INSTALL_DIR_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*INSTALL_DIR="\$(?:WZ_ARTIFACTS|\{WZ_ARTIFACTS\})/(target/[A-Za-z0-9._-]+)""#,
        pyre::M,
    )
});
static PIN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*ZENOHD_VERSION="\$\{ZENOHD_VERSION:-([^}"]+)\}""#,
        pyre::M,
    )
});
static VERSION_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bzenohd v(\S+)", pyre::NONE));

/// The oracles under the artifact root: built on the host, in no tree.
const ORACLES: &str = "the zenohd oracles under the artifact root";
/// The oracles the selftest builds in a directory of its own.
const FIXTURES: &str = "the selftest's own oracles";

const MATCH: &str = "MATCH";
const STALE: &str = "STALE";
const UNREADABLE: &str = "UNREADABLE";
const ABSENT: &str = "ABSENT";

/// Every oracle install directory the build script can produce, in its order.
pub fn population(script_text: &str) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    for m in INSTALL_DIR_RE.finditer(script_text) {
        if !dirs.iter().any(|d| d == m.g(1)) {
            dirs.push(m.g(1).to_string());
        }
    }
    dirs
}

/// The pin, or the script's `SystemExit` message; `shown` is how the build script is named.
fn pin(script_text: &str, shown: &str) -> Result<String, String> {
    match PIN_RE.search(script_text) {
        Some(m) => Ok(wz_corpus::py::strip(m.g(1)).to_string()),
        None => Err(format!(
            "oracle-pin-gate: FAIL -- no `ZENOHD_VERSION=\"${{ZENOHD_VERSION:-…}}\"` \
             default in {shown}. The pin is this gate's only reference; \
             without it every reading below would be compared against nothing."
        )),
    }
}

/// The child's exit within `limit`, or None when it outlived it (it is killed then).
fn wait_for(child: &mut std::process::Child, limit: Duration) -> Option<()> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Some(()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Text file busy: the binary is still open for writing somewhere.
const ETXTBSY: i32 = 26;

/// What the binary itself says, or None when it will not say.
fn binary_version(oracles: Outside<'_>, binary: &Path) -> Option<String> {
    let mut tries = 0;
    let mut child = loop {
        let spawned = oracles
            .command(binary)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        match spawned {
            Ok(child) => break child,
            Err(e) if e.raw_os_error() == Some(ETXTBSY) && tries < 100 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    };
    wait_for(&mut child, Duration::from_secs(60))?;
    let output = child.wait_with_output().ok()?;
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        if let Some(m) = VERSION_RE.search(&text) {
            return Some(m.g(1).to_string());
        }
    }
    None
}

/// The `zenoh` package version recorded beside the binary, when there is one.
fn metadata_version(oracles: Outside<'_>, meta: &Path) -> Option<String> {
    let text = oracles.read_to_string(meta).ok()?;
    // Parsed by the corpus's JSON view, the reading every JSON file of the tree gets.
    let name = "zenoh-cargo-metadata.json";
    let single = Corpus::in_memory([(name, text)]);
    let doc = single.json(name).ok()??;
    for pkg in doc.get("packages")?.as_array()? {
        if pkg.get("name").and_then(|n| n.as_str()) == Some("zenoh") {
            return pkg
                .get("version")
                .and_then(|v| v.as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_string);
        }
    }
    None
}

fn executable(oracles: Outside<'_>, binary: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        oracles
            .metadata(binary)
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        oracles.exists(binary)
    }
}

/// One oracle's class and what was read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    directory: String,
    verdict: &'static str,
    detail: String,
}

fn finding(directory: &str, verdict: &'static str, detail: impl Into<String>) -> Finding {
    Finding {
        directory: directory.to_string(),
        verdict,
        detail: detail.into(),
    }
}

fn inspect(oracles: Outside<'_>, root: &Path, rel_dir: &str, pinned: &str) -> Finding {
    let binary = root.join(rel_dir).join("zenohd");
    if !oracles.exists(&binary) {
        return finding(rel_dir, ABSENT, "not built on this host");
    }
    if !executable(oracles, &binary) {
        return finding(rel_dir, UNREADABLE, "present but not executable");
    }
    let Some(got) = binary_version(oracles, &binary) else {
        return finding(
            rel_dir,
            UNREADABLE,
            "`--version` printed no `zenohd v…` line",
        );
    };
    if got != pinned {
        return finding(
            rel_dir,
            STALE,
            format!("binary says {got}, pin says {pinned}"),
        );
    }
    let meta = root.join(rel_dir).join("zenoh-cargo-metadata.json");
    if oracles.exists(&meta) {
        match metadata_version(oracles, &meta) {
            None => {
                return finding(
                    rel_dir,
                    UNREADABLE,
                    "zenoh-cargo-metadata.json carries no `zenoh` package version",
                )
            }
            Some(mv) if mv != got => {
                return finding(
                    rel_dir,
                    STALE,
                    format!(
                        "binary says {got} but its own metadata says {mv} -- \
                         one of the two was replaced alone"
                    ),
                )
            }
            Some(_) => {}
        }
    }
    finding(rel_dir, MATCH, format!("v{got}"))
}

/// The run over `root`: its report, or the script's `SystemExit` message.
fn run(
    oracles: Outside<'_>,
    root: &Path,
    script_text: &str,
    require: bool,
    shown: &str,
) -> Result<Report, String> {
    let pinned = pin(script_text, shown)?;
    let dirs = population(script_text);
    if dirs.is_empty() {
        return Err(format!(
            "oracle-pin-gate: FAIL -- derived ZERO oracle directories from \
             {shown}. A population of zero reports green by \
             construction, which is the shape this gate exists to refuse."
        ));
    }
    let findings: Vec<Finding> = dirs
        .iter()
        .map(|d| inspect(oracles, root, d, &pinned))
        .collect();
    let bad = findings
        .iter()
        .filter(|f| f.verdict == STALE || f.verdict == UNREADABLE)
        .count();
    let present = findings.iter().filter(|f| f.verdict != ABSENT).count();
    let absent = findings.len() - present;
    let mut report = Report::default();
    for f in &findings {
        report.out(format!(
            "  oracle-pin-gate: {:<10} {} -- {}",
            f.verdict, f.directory, f.detail
        ));
    }
    report.out(format!(
        "  oracle-pin-gate: pin {pinned}; derived {} oracle(s), \
         {present} present, {absent} absent, {bad} off the pin",
        dirs.len()
    ));
    if bad > 0 {
        report.err(
            "  oracle-pin-gate: FAIL -- an oracle this tree builds does not \
             answer with the pinned version. Rebuild it AT THE PIN \
             (`ZENOHD_SRC=<a checkout at the pin> bash scripts/build-zenohd.sh`, \
             with ZENOHD_UNIXPIPE=1 / ZENOHD_VSOCK=1 / ZENOHD_SHM=1 / \
             ZENOHD_STATS=1 for the variants); do NOT move the pin to match a binary, which is the \
             direction that erases what the lanes are measuring.",
        );
        report.code = 1;
        return Ok(report);
    }
    if present == 0 {
        let msg = "  oracle-pin-gate: no oracle is built on this host, so this run \
                   checked NOTHING -- that is a skip, not a pass.";
        if require {
            report.err(msg);
            report.err(
                "  oracle-pin-gate: FAIL -- --require was given and the \
                 population is empty.",
            );
            report.code = 1;
            return Ok(report);
        }
        report.out(msg);
    }
    Ok(report)
}

/// An executable `target/<name>/zenohd` that prints `line` (or `nothing`).
fn stub(root: &Path, name: &str, line: Option<&str>) -> std::io::Result<PathBuf> {
    let dir = root.join("target").join(name);
    std::fs::create_dir_all(&dir)?;
    let binary = dir.join("zenohd");
    let body = match line {
        Some(line) => format!("#!/bin/sh\necho \"{line}\"\n"),
        None => "#!/bin/sh\necho nothing\n".to_string(),
    };
    std::fs::write(&binary, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(dir)
}

const FAKE_SCRIPT: &str = "ZENOHD_VERSION=\"${ZENOHD_VERSION:-9.9.9}\"\n\
INSTALL_DIR=\"$WZ_ARTIFACTS/target/ok\"\n\
INSTALL_DIR=\"$WZ_ARTIFACTS/target/old\"\n\
INSTALL_DIR=\"$WZ_ARTIFACTS/target/mute\"\n\
INSTALL_DIR=\"$WZ_ARTIFACTS/target/gone\"\n\
INSTALL_DIR=\"$WZ_ARTIFACTS/target/meta-disagrees\"\n\
# INSTALL_DIR=\"$WZ_ARTIFACTS/target/a-comment-must-not-count\"\n";

/// The selftest: everything its runs printed, and its failures; or the `SystemExit` one of
/// them raised. `shown` names the build script as the real run would.
fn selftest_run(tracer: &Tracer, shown: &str) -> Result<(Report, Vec<String>), String> {
    let mut printed = Report::default();
    let mut failures: Vec<String> = Vec::new();
    let scratch = TempDir::new("wz-verify-oracle-pin-").map_err(|e| e.to_string())?;
    let root = scratch.path.as_path();
    let oracles = tracer.outside(FIXTURES);
    let made = (|| -> std::io::Result<()> {
        stub(root, "ok", Some("zenohd v9.9.9 built with rustc 1.97.1"))?;
        stub(root, "old", Some("zenohd v1.5.0 built with rustc 1.85.0"))?;
        stub(root, "mute", None)?;
        let d = stub(
            root,
            "meta-disagrees",
            Some("zenohd v9.9.9 built with rustc 1.97.1"),
        )?;
        std::fs::write(
            d.join("zenoh-cargo-metadata.json"),
            r#"{"packages": [{"name": "zenoh", "version": "1.5.0"}]}"#,
        )
    })();
    made.map_err(|e| e.to_string())?;

    let dirs = population(FAKE_SCRIPT);
    let want_dirs = [
        "target/ok",
        "target/old",
        "target/mute",
        "target/gone",
        "target/meta-disagrees",
    ];
    if dirs != want_dirs {
        failures.push(format!(
            "population derived {}; a comment leaked or an entry was lost",
            crate::text::py_str_list(&dirs)
        ));
    }
    if pin(FAKE_SCRIPT, shown).ok().as_deref() != Some("9.9.9") {
        failures.push("pin was not derived from the script".to_string());
    }
    let want = [
        ("target/ok", MATCH),
        ("target/old", STALE),
        ("target/mute", UNREADABLE),
        ("target/gone", ABSENT),
        ("target/meta-disagrees", STALE),
    ];
    for (rel, expected) in want {
        let got = inspect(oracles, root, rel, "9.9.9").verdict;
        if got != expected {
            failures.push(format!("{rel}: expected {expected}, got {got}"));
        }
    }
    let mut call = |text: &str, require: bool| -> Result<u8, String> {
        let report = run(oracles, root, text, require, shown)?;
        printed.stdout.push_str(&report.stdout);
        printed.stderr.push_str(&report.stderr);
        Ok(report.code)
    };
    if call(FAKE_SCRIPT, false)? == 0 {
        failures.push("run() returned 0 with a STALE oracle in the population".to_string());
    }
    let only_ok =
        "ZENOHD_VERSION=\"${ZENOHD_VERSION:-9.9.9}\"\nINSTALL_DIR=\"$WZ_ARTIFACTS/target/ok\"\n";
    if call(only_ok, false)? != 0 {
        failures.push("run() failed on a population whose single oracle matches".to_string());
    }
    let empty =
        "ZENOHD_VERSION=\"${ZENOHD_VERSION:-9.9.9}\"\nINSTALL_DIR=\"$WZ_ARTIFACTS/target/gone\"\n";
    if call(empty, false)? != 0 {
        failures.push("an all-absent population should skip, not fail, unarmed".to_string());
    }
    if call(empty, true)? == 0 {
        failures.push("--require did not fail an empty population".to_string());
    }
    if call("ZENOHD_VERSION=\"${ZENOHD_VERSION:-9.9.9}\"\n", false).is_ok() {
        failures.push("a zero-oracle script did not hard-fail".to_string());
    }
    Ok((printed, failures))
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree (default)"),
    Arg::flag(&["--selftest"], "selftest").help("drive the classes against fixtures"),
    Arg::flag(&["--require"], "require").help("a population with no oracle present is a FAIL, not a skip"),
    Arg::flag(&["--roots"], "roots").help("print the `target/…` oracle roots this gate judges, one per line, and exit. R2326: `wz-verify oracle_provenance_gate` asks this rather than carrying a copy of the four directory names -- a coverage claim derived from the mechanism's own population cannot go stale when a fifth zenohd variant is added."),
])
.description("Every zenohd oracle this tree builds must answer with the pinned version.");

/// The gate.
pub struct OraclePin;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &OraclePin;

impl OraclePin {
    fn shown(cx: &Context) -> String {
        cx.root().join(BUILD_SCRIPT).display().to_string()
    }

    fn script_text(cx: &Context) -> Result<String, String> {
        let shown = Self::shown(cx);
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        match corpus.text(BUILD_SCRIPT) {
            Ok(Some(text)) => Ok(text.to_string()),
            Ok(None) => Err(format!("oracle-pin-gate: FAIL -- {shown} is missing")),
            Err(e) => Err(format!("oracle-pin-gate: FAIL -- {shown}: {e}")),
        }
    }

    fn judge(cx: &Context, require: bool) -> Report {
        let text = match Self::script_text(cx) {
            Ok(text) => text,
            Err(message) => return Report::refused(message),
        };
        let tracer = cx.tracer();
        let given = artifact_root::env_value(tracer);
        let root = match artifact_root::artifact_root(given.as_deref(), cx.root()) {
            Ok(root) => root,
            Err(message) => return Report::refused(message),
        };
        run(
            tracer.outside(ORACLES),
            &root,
            &text,
            require,
            &Self::shown(cx),
        )
        .unwrap_or_else(Report::refused)
    }
}

impl Gate for OraclePin {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/oracle_pin_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("roots") {
            return match Self::script_text(cx) {
                Ok(text) => {
                    let mut report = Report::default();
                    for directory in population(&text) {
                        report.out(directory);
                    }
                    report
                }
                Err(message) => Report::refused(message),
            };
        }
        Self::judge(cx, args.flag("require"))
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        Self::judge(cx, false)
    }

    fn selftest(&self, cx: &Context) -> Report {
        let (mut report, failures) = match selftest_run(cx.tracer(), &Self::shown(cx)) {
            Ok(done) => done,
            Err(message) => return Report::refused(message),
        };
        for f in &failures {
            report.err(format!("  oracle-pin-gate: SELFTEST FAIL -- {f}"));
        }
        if !failures.is_empty() {
            report.code = 1;
            return report;
        }
        report.out("  oracle-pin-gate: selftest passed (5 classes, both verdicts, armed and not)");
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{pin, population, selftest_run, CLI, FAKE_SCRIPT};

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "oracle_pin_gate");
    }

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn oracle_pin_gate_classifies_every_fixture_and_fails_the_stale_run() {
        let (printed, failures) =
            selftest_run(&wz_corpus::Tracer::default(), "scripts/build-zenohd.sh").unwrap();
        assert_eq!(failures, Vec::<String>::new());
        assert!(printed.stdout.contains(
            "  oracle-pin-gate: STALE      target/old -- binary says 1.5.0, pin says 9.9.9\n"
        ));
        assert!(printed
            .stdout
            .contains("  oracle-pin-gate: MATCH      target/ok -- v9.9.9\n"));
    }

    #[test]
    fn oracle_pin_gate_derives_the_population_and_the_pin_from_the_script() {
        assert_eq!(population(FAKE_SCRIPT).len(), 5);
        assert_eq!(
            population(
                "INSTALL_DIR=\"$ROOT/target/x\"\nINSTALL_DIR=\"${WZ_ARTIFACTS}/target/y\"\n"
            ),
            ["target/y"]
        );
        assert_eq!(pin(FAKE_SCRIPT, "b.sh").unwrap(), "9.9.9");
        assert!(pin("x\n", "b.sh").unwrap_err().contains("default in b.sh."));
    }

    #[test]
    fn oracle_pin_gate_reads_its_arguments_as_argparse_does() {
        let parse = |args: &[&str]| CLI.parse("p.py", &argv(args));
        let given = parse(&["--req", "--ro"]).unwrap();
        assert!(given.flag("require") && given.flag("roots") && !given.flag("check"));
        let err = parse(&["--r"]).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err
            .stderr
            .ends_with("p.py: error: ambiguous option: --r could match --require, --roots\n"));
        let err = parse(&["x", "--check", "y"]).unwrap_err();
        assert!(err
            .stderr
            .ends_with("p.py: error: unrecognized arguments: x y\n"));
        let help = parse(&["x", "-h"]).unwrap_err();
        assert_eq!(help.code, 0);
        assert!(help
            .stdout
            .starts_with("usage: p.py [-h] [--check] [--selftest] [--require] [--roots]\n"));
        let err = parse(&["--check=1"]).unwrap_err();
        assert!(err
            .stderr
            .ends_with("argument --check: ignored explicit argument '1'\n"));
    }
}
