// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `home-path-range`: a commit in the pushed range that ADDS a line naming the pusher's home
//! directory is refused, even when a later commit removes it and the tip is clean.
//!
//! The gate `scripts/lib/home-path-scan.sh` and Layer C0 of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh home_path_range_gate`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's. `--term
//! <home> --range <base>..<tip> [--repo REPO]` and `--selftest` print what the script printed, on
//! the same streams, with the same exit codes, and the argv is read as its argparse read it.
//!
//! # The rule
//!
//! `wz_home_path::judge` is the rule: the push hook runs it as that package's binary
//! (`scripts/wz-verify.sh`), which a change of another gate does not build again.
//!
//! A home path in a commit is published even when the tip is clean. For every commit of the pushed
//! range and every file it changes against a parent, a commit whose count of lines naming the term
//! is higher than every parent's added one, and is refused; a merge is charged only for what it
//! adds itself, and the ledger's files are counted as one.
//!
//! It reads commits, not a tree, so its reads are git's (`rev-list`, `diff-tree`, `cat-file`),
//! taken through `wz_corpus::git::command`; the selftest commits real fixture repositories, as
//! the script's does, because the property is about what git stores.
//!
//! # Differences from the script
//!
//! 1. git runs without the variables that locate a repository (`GIT_DIR`, `GIT_WORK_TREE`, ...),
//!    as every reader of `wz_corpus::git` does, so `--repo` is the repository read even inside
//!    a hook that exported them.
//! 2. Without `--repo` the repository is the context's root, where the script reads its working
//!    directory; the two are the same when the tool runs from the root, as the hook runs it.
//! 3. The registry's check is the selftest, the arguments `scripts/run-ci.sh` runs it with: the
//!    hook's `--term` and `--range` are the pusher's and the push's, so no fixed argv grades a
//!    tree.
//! 4. An exception the script does not catch (git that cannot be started, a fixture git that
//!    fails in the selftest, a `RuntimeError` inside the selftest) is printed as the last line of
//!    its traceback, on stderr, exit 1; a git killed by a signal is reported with rc -1, where
//!    Python gives the negative signal number. A path git prints that is not UTF-8 is decoded
//!    with replacement characters, where the script keeps its bytes.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::scratch::TempDir;
use wz_corpus::trace::Outside;
use wz_corpus::Tracer;
use wz_home_path::{grade_range, judge, Finding, Raised, LEDGER, LEDGER_MAIN, LEDGER_SEGMENTS};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[
        "the history of the repository --repo names, through git",
        "the location of the tree",
        "the selftest's own repositories, through git",
    ],
};

/// The last line of the traceback an uncaught exception ends the script with.
fn uncaught(raised: &Raised) -> Report {
    Report::refused(format!("{}: {}", raised.kind, raised.message))
}

/// git cannot be started: the `FileNotFoundError` (or other `OSError`) `subprocess` raises.
fn not_started(e: &std::io::Error) -> Raised {
    let kind = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    Raised {
        kind,
        message: format!("[Errno {}] {e}: 'git'", e.raw_os_error().unwrap_or(0)),
    }
}

/// What the gate reads of a repository's history beside its files.
const HISTORY: &str = "the history of the repository --repo names, through git";
/// What the selftest reads of the repositories it makes.
const FIXTURES: &str = "the selftest's own repositories, through git";

/// A repository read through git, by the reader its reads are recorded under.
#[derive(Clone, Copy)]
struct Git<'a> {
    repo: &'a Path,
    reader: Outside<'a>,
}

/// `git <args>` in `repo`, raising on a non-zero exit (a gate must not read a failed listing as
/// an empty one).
fn git(repo: Git<'_>, args: &[&str]) -> Result<Vec<u8>, Raised> {
    let done = repo
        .reader
        .git_command(repo.repo, args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| not_started(&e))?;
    if !done.status.success() {
        return Err(Raised::runtime(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            done.status.code().unwrap_or(-1),
            py::strip(&py::decode_replace(&done.stderr))
        )));
    }
    Ok(done.stdout)
}

/// The repr of a list of findings, as the selftest's messages print it.
fn findings_repr(found: &[Finding]) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|f| {
            format!(
                "Finding(commit={}, path={}, before={}, after={})",
                py_str(&f.commit),
                py_str(&f.path),
                f.before,
                f.after
            )
        })
        .collect();
    format!("[{}]", items.join(", "))
}

fn check(repo: Git<'_>, term: &str, rev_range: &str) -> Report {
    match judge(&|args| git(repo, args), term, rev_range) {
        Ok(verdict) => Report {
            stdout: verdict.stdout,
            stderr: verdict.stderr,
            code: verdict.code,
        },
        Err(raised) => uncaught(&raised),
    }
}

// ── the selftest: real repositories, real commits ───────────────────────────

const FIXTURE_TERM: &str = "/home/fixture-user";

/// The fixtures' one moment, as git's raw date. With the content and this date fixed every
/// fixture commit, and every range the selftest prints, is the same on each run and machine.
const FIXTURE_DATE: &str = "1767225600 +0000";

/// A fixture repository in a directory of its own.
struct Repo {
    dir: TempDir,
    tracer: Tracer,
}

impl Repo {
    fn new(tracer: &Tracer) -> Result<Repo, Raised> {
        let dir = TempDir::new("home-path-range-").map_err(|e| Raised {
            kind: "OSError",
            message: e.to_string(),
        })?;
        Ok(Repo {
            dir,
            tracer: tracer.clone(),
        })
    }

    fn path(&self) -> &Path {
        &self.dir.path
    }

    /// The repository as the gate reads one.
    fn git(&self) -> Git<'_> {
        Git {
            repo: self.path(),
            reader: self.tracer.outside(FIXTURES),
        }
    }

    /// `git <args>` with the fixtures' people and date, checked: its stripped stdout.
    fn run(&self, args: &[&str]) -> Result<String, Raised> {
        let done = self
            .tracer
            .outside(FIXTURES)
            .git_command(self.path(), args)
            .envs([
                ("GIT_AUTHOR_NAME", "t"),
                ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
                ("GIT_COMMITTER_NAME", "t"),
                ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
                ("GIT_AUTHOR_DATE", FIXTURE_DATE),
                ("GIT_COMMITTER_DATE", FIXTURE_DATE),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
                ("GIT_CONFIG_SYSTEM", "/dev/null"),
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| not_started(&e))?;
        if !done.status.success() {
            let mut argv = vec!["git".to_string(), "-C".to_string()];
            argv.push(self.path().display().to_string());
            argv.extend(args.iter().map(|a| a.to_string()));
            return Err(Raised {
                kind: "subprocess.CalledProcessError",
                message: format!(
                    "Command '{}' returned non-zero exit status {}.",
                    py_str_list(&argv),
                    done.status.code().unwrap_or(-1)
                ),
            });
        }
        Ok(py::strip(&py::decode_replace(&done.stdout)).to_string())
    }

    fn write(&self, rel: &str, body: Option<&str>) -> Result<(), Raised> {
        let target = self.path().join(rel);
        let io = |e: std::io::Error| Raised {
            kind: "OSError",
            message: e.to_string(),
        };
        match body {
            None => std::fs::remove_file(&target).map_err(io),
            Some(body) => {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                std::fs::write(&target, body).map_err(io)
            }
        }
    }

    fn commit(&self, msg: &str, files: &[(&str, Option<&str>)]) -> Result<String, Raised> {
        for (rel, body) in files {
            self.write(rel, *body)?;
        }
        self.run(&["add", "-A"])?;
        self.run(&["commit", "-q", "-m", msg])?;
        self.run(&["rev-parse", "HEAD"])
    }

    /// A repository whose base commit already names the term in a ledger-shaped file, so an
    /// absolute per-commit count would refuse everything.
    fn fresh(tracer: &Tracer) -> Result<(Repo, String), Raised> {
        let repo = Repo::new(tracer)?;
        repo.run(&["init", "-q", "-b", "main"])?;
        let leak = leak();
        let base = repo.commit(
            "base",
            &[
                ("ledger.json", Some(&leak.repeat(3))),
                ("a.txt", Some("clean\n")),
            ],
        )?;
        Ok((repo, base))
    }

    fn verdict(&self, base: &str) -> Result<(u8, Vec<Finding>), Raised> {
        let (_, _, found) = grade_range(
            &|args| git(self.git(), args),
            FIXTURE_TERM,
            &format!("{base}..HEAD"),
        )?;
        Ok((u8::from(!found.is_empty()), found))
    }
}

fn leak() -> String {
    format!("path = {FIXTURE_TERM}/checkout\n")
}

fn named(found: &[Finding]) -> Vec<(&str, &str)> {
    found
        .iter()
        .map(|f| (f.commit.as_str(), f.path.as_str()))
        .collect()
}

fn short(commit: &str) -> String {
    commit.chars().take(12).collect()
}

/// One arm of the selftest: what it found wrong, appended to `failures`; what its command-line
/// calls printed, appended to `log`.
type Arm = fn(&Tracer, &mut Vec<String>, &mut Report) -> Result<(), Raised>;

/// The defect: an intermediate commit adds the line, the tip removes it. The tip is clean, so a
/// checkout scan is green; the range is not.
fn arm_intermediate_add_then_remove(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    let mid = repo.commit("adds", &[("a.txt", Some(&format!("clean\n{}", leak())))])?;
    repo.commit("removes", &[("a.txt", Some("clean\n"))])?;
    let tip = tracer
        .outside(FIXTURES)
        .read_to_string(repo.path().join("a.txt"))
        .unwrap_or_default();
    let (rc, found) = repo.verdict(&base)?;
    if tip.contains(FIXTURE_TERM) {
        failures.push("fixture error: the tip should be clean".to_string());
    }
    if rc != 1 || named(&found) != [(mid.as_str(), "a.txt")] {
        failures.push(format!(
            "intermediate add then remove: wanted exactly {} a.txt, got {}",
            short(&mid),
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// A clean range, over a file that already names the term, is green.
fn arm_clean_range(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    repo.commit("edit", &[("a.txt", Some("still clean\n"))])?;
    let grown = format!("{}extra\n", leak().repeat(3));
    repo.commit("unrelated ledger edit", &[("ledger.json", Some(&grown))])?;
    let (rc, found) = repo.verdict(&base)?;
    if rc != 0 {
        failures.push(format!(
            "a range adding no home-path line must pass, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// Appending one more home-path line to a file that already has three is a raise (3 -> 4).
fn arm_raise_over_base(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    let bad = repo.commit("ledger raise", &[("ledger.json", Some(&leak().repeat(4)))])?;
    let (_, found) = repo.verdict(&base)?;
    let got: Vec<(&str, usize, usize)> = found
        .iter()
        .map(|f| (f.commit.as_str(), f.before, f.after))
        .collect();
    if got != [(bad.as_str(), 3, 4)] {
        failures.push(format!(
            "a raise over the base count must be named 3 -> 4, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// A commit that lowers the count is fine (a rewrite repaired it).
fn arm_lowered_count(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    repo.commit("lowers", &[("ledger.json", Some(&leak().repeat(2)))])?;
    let (rc, found) = repo.verdict(&base)?;
    if rc != 0 {
        failures.push(format!(
            "lowering the count must pass, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// A file added then deleted inside the range is named.
fn arm_added_then_deleted(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    let added = repo.commit("new file", &[("b.txt", Some(&leak()))])?;
    repo.commit("delete it", &[("b.txt", None)])?;
    let (_, found) = repo.verdict(&base)?;
    if named(&found) != [(added.as_str(), "b.txt")] {
        failures.push(format!(
            "a file added then deleted inside the range must be named, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// A merge is not charged for a side branch's blob that is in the range as its own commit.
fn arm_clean_merge(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    repo.run(&["checkout", "-q", "-b", "side"])?;
    let side = repo.commit("side adds", &[("s.txt", Some(&leak()))])?;
    repo.run(&["checkout", "-q", "main"])?;
    repo.commit("main edit", &[("a.txt", Some("main\n"))])?;
    repo.run(&["merge", "-q", "--no-ff", "-m", "merge", "side"])?;
    let (_, found) = repo.verdict(&base)?;
    let mut names = named(&found);
    names.sort();
    if names != [(side.as_str(), "s.txt")] {
        failures.push(format!(
            "a clean merge must not be charged for the side branch, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// An evil merge (the resolution itself adds the line) is charged.
fn arm_evil_merge(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    repo.run(&["checkout", "-q", "-b", "side"])?;
    repo.commit("side edit", &[("s.txt", Some("side\n"))])?;
    repo.run(&["checkout", "-q", "main"])?;
    repo.commit("main edit", &[("a.txt", Some("main\n"))])?;
    repo.run(&["merge", "-q", "--no-commit", "--no-ff", "side"])?;
    repo.write("a.txt", Some(&format!("main\n{}", leak())))?;
    repo.run(&["add", "-A"])?;
    repo.run(&["commit", "-q", "-m", "evil merge"])?;
    let merge = repo.run(&["rev-parse", "HEAD"])?;
    let (_, found) = repo.verdict(&base)?;
    if named(&found) != [(merge.as_str(), "a.txt")] {
        failures.push(format!(
            "an evil merge must be charged for its own addition, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// The sealed ledger: moving ledger lines into a segment adds nothing, and appending a line to
/// the ledger is named once, as the ledger.
fn arm_sealed_ledger(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let repo = Repo::new(tracer)?;
    repo.run(&["init", "-q", "-b", "main"])?;
    let leak = leak();
    let base = repo.commit("base", &[(LEDGER_MAIN, Some(&leak.repeat(3)))])?;
    let first = format!("{LEDGER_SEGMENTS}segment-0001.json");
    repo.commit(
        "seal",
        &[(LEDGER_MAIN, Some(&leak)), (&first, Some(&leak.repeat(2)))],
    )?;
    let (rc, found) = repo.verdict(&base)?;
    if rc != 0 {
        failures.push(format!(
            "moving ledger lines into a segment must pass, got {}",
            findings_repr(&found)
        ));
    }
    let second = format!("{LEDGER_SEGMENTS}segment-0002.json");
    let grew = repo.commit("append", &[(&second, Some(&leak))])?;
    let (_, found) = repo.verdict(&base)?;
    let want = Finding {
        commit: grew,
        path: LEDGER.to_string(),
        before: 0,
        after: 1,
    };
    if found != [want] {
        failures.push(format!(
            "a line added to the ledger must be named as the ledger, got {}",
            findings_repr(&found)
        ));
    }
    Ok(())
}

/// The command line: a bad range and an empty term fail; a good range prints its population.
fn arm_command_line(
    tracer: &Tracer,
    failures: &mut Vec<String>,
    log: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh(tracer)?;
    repo.commit("edit", &[("a.txt", Some("x\n"))])?;
    let range = format!("{base}..HEAD");
    let mut call = |term: &str, rev_range: &str| {
        let report = check(repo.git(), term, rev_range);
        log.stdout.push_str(&report.stdout);
        log.stderr.push_str(&report.stderr);
        report.code
    };
    if call(FIXTURE_TERM, "no-such-ref..HEAD") != 1 {
        failures.push("an unresolvable range must fail, not pass as empty".to_string());
    }
    if call("", &range) != 1 {
        failures.push("an empty term must fail".to_string());
    }
    if call(FIXTURE_TERM, &range) != 0 {
        failures.push("a clean range must pass through the command line entry".to_string());
    }
    Ok(())
}

const ARMS: [Arm; 9] = [
    arm_intermediate_add_then_remove,
    arm_clean_range,
    arm_raise_over_base,
    arm_lowered_count,
    arm_added_then_deleted,
    arm_clean_merge,
    arm_evil_merge,
    arm_sealed_ledger,
    arm_command_line,
];

fn selftest(tracer: &Tracer) -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for arm in ARMS {
        if let Err(raised) = arm(tracer, &mut failures, &mut report) {
            let mut uncaught = uncaught(&raised);
            uncaught.stdout = std::mem::take(&mut report.stdout);
            uncaught.stderr = std::mem::take(&mut report.stderr) + &uncaught.stderr;
            return uncaught;
        }
    }
    for f in &failures {
        report.err(format!("home-path-range: SELFTEST FAIL -- {f}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(
        "home-path-range: selftest passed -- a commit that adds a home-path line is named even \
         when a later commit removes it (clean tip); a raise over a base that already carries \
         lines is named with its counts; a clean range, a lowered count, and a clean merge pass; \
         an evil merge, a file added then deleted, an unresolvable range and an empty term are \
         refused",
    );
    report
}

/// The gate.
pub struct HomePathRangeGate;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--selftest"], "selftest"),
    Arg::value(&["--term"], "term").help("the home directory to look for (the shell passes $HOME)"),
    Arg::value(&["--range"], "rev_range").help("<base>..<tip>"),
    Arg::value(&["--repo"], "repo")
        .default(".")
        .help("repository to read (default: cwd)"),
])
.description(
    "R3190 (no register item) -- A HOME PATH IN A COMMIT IS PUBLISHED EVEN WHEN THE TIP IS CLEAN.",
);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HomePathRangeGate;

impl Gate for HomePathRangeGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify home_path_range_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The range of commits a push publishes, under the home directory the shell passes.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--term", "/nonexistent-home", "--range", "HEAD~1..HEAD"]]
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    fn check(&self, cx: &Context) -> Report {
        selftest(cx.tracer())
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx.tracer())
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest(cx.tracer());
        }
        let repo = match args.value("repo") {
            Some(".") | None => cx.root().to_path_buf(),
            Some(repo) => PathBuf::from(repo),
        };
        match (args.value("term"), args.value("rev_range")) {
            (Some(term), Some(rev_range)) if !term.is_empty() && !rev_range.is_empty() => {
                let repo = Git {
                    repo: &repo,
                    reader: cx.tracer().outside(HISTORY),
                };
                check(repo, term, rev_range)
            }
            _ => CLI
                .error(prog, "--term and --range are required (or --selftest)")
                .into(),
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "home_path_range_gate");
    }

    fn arm_holds(arm: Arm) {
        let mut failures = Vec::new();
        let mut log = Report::default();
        arm(&Tracer::default(), &mut failures, &mut log).expect("the fixture's git runs");
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn an_intermediate_add_is_named_under_a_clean_tip() {
        arm_holds(arm_intermediate_add_then_remove);
    }

    #[test]
    fn a_clean_range_over_named_lines_passes() {
        arm_holds(arm_clean_range);
    }

    #[test]
    fn a_raise_over_the_base_is_named_with_its_counts() {
        arm_holds(arm_raise_over_base);
    }

    #[test]
    fn a_lowered_count_passes() {
        arm_holds(arm_lowered_count);
    }

    #[test]
    fn a_file_added_then_deleted_is_named() {
        arm_holds(arm_added_then_deleted);
    }

    #[test]
    fn a_clean_merge_is_not_charged_for_its_side() {
        arm_holds(arm_clean_merge);
    }

    #[test]
    fn an_evil_merge_is_charged() {
        arm_holds(arm_evil_merge);
    }

    #[test]
    fn the_sealed_ledger_counts_as_one() {
        arm_holds(arm_sealed_ledger);
    }

    #[test]
    fn the_command_line_refuses_a_bad_range_and_term() {
        arm_holds(arm_command_line);
    }

    #[test]
    fn the_selftest_prints_its_command_line_calls_and_passes() {
        let report = selftest(&Tracer::default());
        assert_eq!(report.code, 0, "{}", report.stderr);
        let out: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(out.len(), 2);
        assert!(out[0].starts_with("  home-path-range: 1 commit(s) in "));
        assert!(out[0].ends_with("..HEAD, 2 blob version(s) counted, 0 added home-path file(s)"));
        assert!(out[1].starts_with("home-path-range: selftest passed -- a commit that adds"));
        let err: Vec<&str> = report.stderr.lines().collect();
        // git words a bad revision over several lines of its own, carried as it said them.
        assert!(err.len() >= 2, "{err:?}");
        assert!(err[0].starts_with(
            "home-path-range FAIL: git rev-list --reverse --parents no-such-ref..HEAD failed \
             (128): "
        ));
        assert_eq!(
            err[err.len() - 1],
            "home-path-range FAIL: the term is empty or /, so there is nothing to scan for"
        );
    }

    #[test]
    fn a_finding_is_reported_with_its_short_commit() {
        let tracer = Tracer::default();
        let (repo, base) = Repo::fresh(&tracer).expect("a fixture");
        let added = repo
            .commit("adds", &[("a.txt", Some(&format!("clean\n{}", leak())))])
            .expect("a commit");
        let report = check(repo.git(), FIXTURE_TERM, &format!("{base}..HEAD"));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            format!(
                "  home-path-range: 1 commit(s) in {base}..HEAD, 2 blob version(s) counted, 1 \
                 added home-path file(s)\n"
            )
        );
        assert_eq!(
            report.stderr,
            format!(
                "    {} a.txt: 0 -> 1 line(s) naming this home\n  home-path-range FAIL: a pushed \
                 commit ADDS a line naming this home directory.\n    A later commit that removes \
                 it does not help: the blob of this commit is sent\n    too, origin is public, \
                 and a push does not un-publish. Rewrite the unpushed\n    commits so that none \
                 of them carries the line, then push.\n",
                &added[..12]
            )
        );
        let slash = check(repo.git(), "/", &format!("{base}..HEAD"));
        assert_eq!(slash.code, 1);
        assert_eq!(
            slash.stderr,
            "home-path-range FAIL: the term is empty or /, so there is nothing to scan for\n"
        );
        let nowhere = Git {
            repo: Path::new("/nonexistent"),
            reader: tracer.outside(FIXTURES),
        };
        let elsewhere = check(nowhere, FIXTURE_TERM, "a..b");
        assert_eq!(elsewhere.code, 1);
        assert!(elsewhere.stderr.starts_with(
            "home-path-range FAIL: git rev-list --reverse --parents a..b failed (128): "
        ));
    }

    #[test]
    fn the_argv_is_read_as_the_script_reads_it() {
        const USAGE: &str = "usage: wz-verify home_path_range_gate [-h] [--selftest] [--term TERM]
                                      [--range REV_RANGE] [--repo REPO]";

        const HELP: &str = "usage: wz-verify home_path_range_gate [-h] [--selftest] [--term TERM]
                                      [--range REV_RANGE] [--repo REPO]

R3190 (no register item) -- A HOME PATH IN A COMMIT IS PUBLISHED EVEN WHEN THE
TIP IS CLEAN.

options:
  -h, --help         show this help message and exit
  --selftest
  --term TERM        the home directory to look for (the shell passes $HOME)
  --range REV_RANGE  <base>..<tip>
  --repo REPO        repository to read (default: cwd)
";

        let cx = Context::new(PathBuf::from("/nonexistent"));
        let run = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            HomePathRangeGate.main(&cx, &argv)
        };
        let bare = run(&[]);
        assert_eq!(bare.code, 2);
        assert_eq!(
            bare.stderr,
            format!(
                "{USAGE}\nwz-verify home_path_range_gate: error: --term and --range are required (or \
                 --selftest)\n"
            )
        );
        assert_eq!(run(&["--term", "/home/x"]).code, 2);
        assert_eq!(run(&["--term=", "--range", "a..b"]).code, 2);
        let ambiguous = run(&["--r", "x"]);
        assert_eq!(ambiguous.code, 2);
        assert!(ambiguous.stderr.ends_with(
            "wz-verify home_path_range_gate: error: ambiguous option: --r could match --range, --repo\n"
        ));
        let missing = run(&["--term"]);
        assert!(missing.stderr.ends_with(
            "wz-verify home_path_range_gate: error: argument --term: expected one argument\n"
        ));
        let help = run(&["-h"]);
        assert_eq!((help.code, help.stdout.as_str()), (0, HELP));
        let graded = run(&["--te", "/home/x", "--ra", "a..b"]);
        assert_eq!(graded.code, 1);
        assert!(graded
            .stderr
            .starts_with("home-path-range FAIL: git rev-list --reverse --parents a..b failed"));
    }
}
