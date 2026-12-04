// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `home-path-range`: a commit in the pushed range that ADDS a line naming the pusher's home
//! directory is refused, even when a later commit removes it and the tip is clean.
//!
//! The port of `scripts/lib/home_path_range_gate.py`, whose docstring states the defect, the
//! measure (per commit, per changed blob, lines naming the term against every parent; a merge
//! charged only for what it adds itself; the ledger's files counted as one) and what it will not
//! do. `--term <home> --range <base>..<tip> [--repo REPO]` and `--selftest` print what the script
//! prints, on the same streams, with the same exit codes, and the argv is read as its argparse
//! reads it.
//!
//! It reads commits, not a tree, so its reads are git's (`rev-list`, `diff-tree`, `cat-file`),
//! taken through `wz_corpus::git::command`; the selftest commits real fixture repositories, as
//! the script's does, because the property is about what git stores.
//!
//! Deliberate differences:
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

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use wz_corpus::git::command;
use wz_corpus::py;
use wz_corpus::scratch::TempDir;

use crate::gate::{prog, Context, Gate, Report};
use crate::text::{py_str, py_str_list};

const GITLINK_MODE: &str = "160000";

// The append-only ledger is one record across files: the store's main file and the segments its
// frozen entries are sealed into. A commit that moves a line from one to another adds nothing,
// so the ledger's paths are counted together and graded as one, under this name.
const LEDGER_MAIN: &str = "docs/.atomic/workspace.atomic.json";
const LEDGER_SEGMENTS: &str = "docs/.atomic/ledger/";
const LEDGER: &str =
    "the ledger (docs/.atomic/workspace.atomic.json and docs/.atomic/ledger/*.json)";

fn is_ledger(path: &str) -> bool {
    path == LEDGER_MAIN || (path.starts_with(LEDGER_SEGMENTS) && path.ends_with(".json"))
}

/// An exception the script raises: its class and its message.
#[derive(Debug)]
struct Raised {
    kind: &'static str,
    message: String,
}

impl Raised {
    fn runtime(message: String) -> Raised {
        Raised {
            kind: "RuntimeError",
            message,
        }
    }

    /// The last line of the traceback an uncaught one ends the script with.
    fn uncaught(&self) -> Report {
        Report::refused(format!("{}: {}", self.kind, self.message))
    }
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

/// `git <args>` in `repo`, raising on a non-zero exit (a gate must not read a failed listing as
/// an empty one).
fn git(repo: &Path, args: &[&str]) -> Result<Vec<u8>, Raised> {
    let done = command(repo, args)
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

/// `haystack.find(needle, from)`.
fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let tail = haystack.get(from..)?;
    if needle.is_empty() {
        return Some(from);
    }
    let first = needle[0];
    let mut at = 0;
    while at + needle.len() <= tail.len() {
        let skip = tail[at..].iter().position(|&b| b == first)?;
        at += skip;
        if tail.len() - at < needle.len() {
            return None;
        }
        if &tail[at..at + needle.len()] == needle {
            return Some(from + at);
        }
        at += 1;
    }
    None
}

/// Distinct lines holding `term`, walking over the matches and not over every line: the ledger
/// is tens of megabytes and names the term on a few lines.
fn lines_naming(data: &[u8], term: &[u8]) -> usize {
    // The script loops forever on an empty term; its command line refuses one first.
    if term.is_empty() {
        return 0;
    }
    let mut lines = 0;
    let mut last_start = None;
    let mut pos = find(data, term, 0);
    while let Some(at) = pos {
        let start = data[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        if last_start != Some(start) {
            lines += 1;
            last_start = Some(start);
        }
        let Some(end) = find(data, b"\n", at) else {
            break;
        };
        pos = find(data, term, end);
    }
    lines
}

/// Lines naming the term in a blob, memoised by object id: commit N's new blob is commit N+1's
/// old one, so each version is read once.
struct LineCounter<'r> {
    repo: &'r Path,
    term: Vec<u8>,
    memo: HashMap<String, usize>,
    blobs_read: usize,
}

impl LineCounter<'_> {
    fn count(&mut self, oid: &str) -> Result<usize, Raised> {
        if !oid.is_empty() && oid.chars().all(|c| c == '0') {
            return Ok(0);
        }
        if let Some(count) = self.memo.get(oid) {
            return Ok(*count);
        }
        let data = git(self.repo, &["cat-file", "blob", oid])?;
        self.blobs_read += 1;
        let count = lines_naming(&data, &self.term);
        self.memo.insert(oid.to_string(), count);
        Ok(count)
    }
}

/// `(path, old_oid, new_oid)` for each blob `commit` changes against `parent`.
fn changed_blobs(
    repo: &Path,
    parent: Option<&str>,
    commit: &str,
) -> Result<Vec<(String, String, String)>, Raised> {
    let out = match parent {
        None => git(
            repo,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--root",
                "--no-renames",
                "--no-commit-id",
                "--diff-filter=ACMRT",
                commit,
            ],
        )?,
        Some(parent) => git(
            repo,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--no-commit-id",
                "--diff-filter=ACMRT",
                parent,
                commit,
            ],
        )?,
    };
    let fields: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let mut rows = Vec::new();
    let mut i = 0;
    while i + 1 < fields.len() {
        let meta = String::from_utf8_lossy(fields[i]);
        let path = String::from_utf8_lossy(fields[i + 1]).into_owned();
        i += 2;
        let Some(meta) = meta.strip_prefix(':') else {
            continue;
        };
        let words = py::split_ws(meta);
        let [old_mode, new_mode, old_oid, new_oid, ..] = words.as_slice() else {
            continue;
        };
        if *old_mode == GITLINK_MODE || *new_mode == GITLINK_MODE {
            continue;
        }
        rows.push((path, old_oid.to_string(), new_oid.to_string()));
    }
    Ok(rows)
}

/// A commit that raised the count of one path over every parent.
#[derive(Debug, PartialEq)]
struct Finding {
    commit: String,
    path: String,
    before: usize,
    after: usize,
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

/// `(commits, blobs_read, findings)` for `rev_range`.
fn grade_range(
    repo: &Path,
    term: &str,
    rev_range: &str,
) -> Result<(usize, usize, Vec<Finding>), Raised> {
    let mut counter = LineCounter {
        repo,
        term: term.as_bytes().to_vec(),
        memo: HashMap::new(),
        blobs_read: 0,
    };
    let listed = git(repo, &["rev-list", "--reverse", "--parents", rev_range])?;
    let listed = String::from_utf8_lossy(&listed);
    let lines = py::splitlines(&listed);
    let mut findings = Vec::new();
    for line in &lines {
        let words = py::split_ws(line);
        let Some((commit, parents)) = words.split_first() else {
            continue;
        };
        let parents: Vec<Option<&str>> = if parents.is_empty() {
            vec![None]
        } else {
            parents.iter().copied().map(Some).collect()
        };
        // A path is this commit's own addition only if the count rose over every parent: a path
        // equal to one parent's blob is absent from that parent's diff and drops out.
        let mut per_parent: Vec<BTreeMap<String, (usize, usize)>> = Vec::new();
        for parent in parents {
            let mut raised_here = BTreeMap::new();
            // A ledger file the commit leaves alone counts the same on both sides, so the
            // ledger's change is the sum over the ledger files it changed.
            let mut ledger = (0, 0);
            for (path, old_oid, new_oid) in changed_blobs(repo, parent, commit)? {
                let (before, after) = (counter.count(&old_oid)?, counter.count(&new_oid)?);
                if is_ledger(&path) {
                    ledger.0 += before;
                    ledger.1 += after;
                } else if after > before {
                    raised_here.insert(path, (before, after));
                }
            }
            if ledger.1 > ledger.0 {
                raised_here.insert(LEDGER.to_string(), ledger);
            }
            per_parent.push(raised_here);
        }
        for (path, (_, after)) in &per_parent[0] {
            if !per_parent.iter().all(|r| r.contains_key(path)) {
                continue;
            }
            let before = per_parent.iter().map(|r| r[path].0).max().unwrap_or(0);
            findings.push(Finding {
                commit: commit.to_string(),
                path: path.clone(),
                before,
                after: *after,
            });
        }
    }
    Ok((lines.len(), counter.blobs_read, findings))
}

fn check(repo: &Path, term: &str, rev_range: &str) -> Report {
    if term.is_empty() || term == "/" {
        return Report::refused(
            "home-path-range FAIL: the term is empty or /, so there is nothing to scan for",
        );
    }
    let (commits, blobs, findings) = match grade_range(repo, term, rev_range) {
        Ok(graded) => graded,
        Err(raised) if raised.kind == "RuntimeError" => {
            return Report::refused(format!("home-path-range FAIL: {}", raised.message))
        }
        Err(raised) => return raised.uncaught(),
    };
    let mut report = Report::default();
    report.out(format!(
        "  home-path-range: {commits} commit(s) in {rev_range}, {blobs} blob version(s) counted, \
         {} added home-path file(s)",
        findings.len()
    ));
    if findings.is_empty() {
        return report;
    }
    for f in &findings {
        let short: String = f.commit.chars().take(12).collect();
        report.err(format!(
            "    {short} {}: {} -> {} line(s) naming this home",
            f.path, f.before, f.after
        ));
    }
    report.err(concat!(
        "  home-path-range FAIL: a pushed commit ADDS a line naming this home directory.\n",
        "    A later commit that removes it does not help: the blob of this commit is sent\n",
        "    too, origin is public, and a push does not un-publish. Rewrite the unpushed\n",
        "    commits so that none of them carries the line, then push."
    ));
    report.code = 1;
    report
}

// ── the selftest: real repositories, real commits ───────────────────────────

const FIXTURE_TERM: &str = "/home/fixture-user";

/// The fixtures' one moment, as git's raw date. With the content and this date fixed every
/// fixture commit, and every range the selftest prints, is the same on each run and machine.
const FIXTURE_DATE: &str = "1767225600 +0000";

/// A fixture repository in a directory of its own.
struct Repo {
    dir: TempDir,
}

impl Repo {
    fn new() -> Result<Repo, Raised> {
        let dir = TempDir::new("home-path-range-").map_err(|e| Raised {
            kind: "OSError",
            message: e.to_string(),
        })?;
        Ok(Repo { dir })
    }

    fn path(&self) -> &Path {
        &self.dir.path
    }

    /// `git <args>` with the fixtures' people and date, checked: its stripped stdout.
    fn run(&self, args: &[&str]) -> Result<String, Raised> {
        let done = command(self.path(), args)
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
    fn fresh() -> Result<(Repo, String), Raised> {
        let repo = Repo::new()?;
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
        let (_, _, found) = grade_range(self.path(), FIXTURE_TERM, &format!("{base}..HEAD"))?;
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
type Arm = fn(&mut Vec<String>, &mut Report) -> Result<(), Raised>;

/// The defect: an intermediate commit adds the line, the tip removes it. The tip is clean, so a
/// checkout scan is green; the range is not.
fn arm_intermediate_add_then_remove(
    failures: &mut Vec<String>,
    _: &mut Report,
) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
    let mid = repo.commit("adds", &[("a.txt", Some(&format!("clean\n{}", leak())))])?;
    repo.commit("removes", &[("a.txt", Some("clean\n"))])?;
    let tip = std::fs::read_to_string(repo.path().join("a.txt")).unwrap_or_default();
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
fn arm_clean_range(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_raise_over_base(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_lowered_count(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_added_then_deleted(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_clean_merge(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_evil_merge(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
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
fn arm_sealed_ledger(failures: &mut Vec<String>, _: &mut Report) -> Result<(), Raised> {
    let repo = Repo::new()?;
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
fn arm_command_line(failures: &mut Vec<String>, log: &mut Report) -> Result<(), Raised> {
    let (repo, base) = Repo::fresh()?;
    repo.commit("edit", &[("a.txt", Some("x\n"))])?;
    let range = format!("{base}..HEAD");
    let mut call = |term: &str, rev_range: &str| {
        let report = check(repo.path(), term, rev_range);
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

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for arm in ARMS {
        if let Err(raised) = arm(&mut failures, &mut report) {
            let mut uncaught = raised.uncaught();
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

// ── the script's argparse ───────────────────────────────────────────────────
/// An option string of the script's parser, in the order argparse registers them, and whether
/// its action takes one value. `-h` and `--help` come first, as argparse adds them.
struct Opt {
    name: &'static str,
    takes: bool,
}

/// What `parse_args` read: each option given, in order, with the value of one that takes one.
#[derive(Default)]
struct Args {
    given: Vec<(&'static str, Option<String>)>,
}

impl Args {
    fn flag(&self, name: &str) -> bool {
        self.given.iter().any(|(given, _)| *given == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.given
            .iter()
            .rev()
            .find(|(given, _)| *given == name)
            .and_then(|(_, value)| value.as_deref())
    }
}

/// How argparse classes one argument before it acts on any.
enum Class {
    /// An option of the parser, with the value attached to it (`--x=v`, `-hv`).
    Opt(usize, Option<String>),
    /// An option string the parser does not know.
    Unknown,
    /// An argument that is no option.
    Positional,
}

fn classify(arg: &str, opts: &[Opt]) -> Result<Class, String> {
    if !arg.starts_with('-') {
        return Ok(Class::Positional);
    }
    if let Some(i) = opts.iter().position(|opt| opt.name == arg) {
        return Ok(Class::Opt(i, None));
    }
    if arg.chars().count() == 1 {
        return Ok(Class::Positional);
    }
    if let Some((flag, value)) = arg.split_once('=') {
        if let Some(i) = opts.iter().position(|opt| opt.name == flag) {
            return Ok(Class::Opt(i, Some(value.to_string())));
        }
    }
    let mut tuples: Vec<(usize, Option<String>)> = Vec::new();
    if arg.starts_with("--") {
        let (prefix, explicit) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some(value.to_string())),
            None => (arg, None),
        };
        for (i, opt) in opts.iter().enumerate() {
            if opt.name.starts_with(prefix) {
                tuples.push((i, explicit.clone()));
            }
        }
    } else {
        let short: String = arg.chars().take(2).collect();
        let rest: String = arg.chars().skip(2).collect();
        for (i, opt) in opts.iter().enumerate() {
            if opt.name == short {
                tuples.push((i, Some(rest.clone())));
            } else if opt.name.starts_with(arg) {
                tuples.push((i, None));
            }
        }
    }
    if tuples.len() > 1 {
        let names: Vec<&str> = tuples.iter().map(|(i, _)| opts[*i].name).collect();
        return Err(format!(
            "ambiguous option: {arg} could match {}",
            names.join(", ")
        ));
    }
    if let Some((i, explicit)) = tuples.pop() {
        return Ok(Class::Opt(i, explicit));
    }
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let body = &arg[1..];
    let negative = digits(body)
        || body
            .split_once('.')
            .is_some_and(|(a, b)| (a.is_empty() || digits(a)) && digits(b));
    if negative || arg.contains(' ') {
        return Ok(Class::Positional);
    }
    Ok(Class::Unknown)
}

/// The name argparse gives an option's action in an error: `-h/--help` for help.
fn action_name(opt: &Opt) -> &'static str {
    if opt.name == "-h" || opt.name == "--help" {
        "-h/--help"
    } else {
        opt.name
    }
}

/// `ArgumentParser.parse_args` over a parser of options only: the options read, or the report
/// argparse ends the process with (the help, exit 0, or an error, exit 2).
fn parse_args(
    argv: &[String],
    opts: &[Opt],
    usage: &str,
    help: &str,
    prog: &str,
) -> Result<Args, Report> {
    let error = |message: &str| Report::usage_error(usage.trim_end(), prog, message);
    let mut classes = Vec::with_capacity(argv.len());
    let mut rest_positional = false;
    for arg in argv {
        if rest_positional {
            classes.push(Class::Positional);
            continue;
        }
        if arg == "--" {
            rest_positional = true;
            classes.push(Class::Unknown);
            continue;
        }
        match classify(arg, opts) {
            Ok(class) => classes.push(class),
            Err(message) => return Err(error(&message)),
        }
    }
    let mut args = Args::default();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match &classes[i] {
            Class::Opt(index, explicit) => {
                let opt = &opts[*index];
                if opt.takes {
                    let value = match explicit {
                        Some(value) => value.clone(),
                        None => match classes.get(i + 1) {
                            Some(Class::Positional) => {
                                i += 1;
                                argv[i].clone()
                            }
                            _ => {
                                return Err(error(&format!(
                                    "argument {}: expected one argument",
                                    action_name(opt)
                                )))
                            }
                        },
                    };
                    args.given.push((opt.name, Some(value)));
                } else if let Some(value) = explicit {
                    return Err(error(&format!(
                        "argument {}: ignored explicit argument {}",
                        action_name(opt),
                        py_str(value)
                    )));
                } else if action_name(opt) == "-h/--help" {
                    let mut report = Report::default();
                    report.stdout.push_str(help);
                    return Err(report);
                } else {
                    args.given.push((opt.name, None));
                }
            }
            Class::Unknown | Class::Positional => extras.push(&argv[i]),
        }
        i += 1;
    }
    if !extras.is_empty() {
        return Err(error(&format!(
            "unrecognized arguments: {}",
            extras.join(" ")
        )));
    }
    Ok(args)
}

const USAGE: &str = "usage: home_path_range_gate.py [-h] [--selftest] [--term TERM]
                               [--range REV_RANGE] [--repo REPO]";

const HELP: &str = "usage: home_path_range_gate.py [-h] [--selftest] [--term TERM]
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

const OPTS: [Opt; 6] = [
    Opt {
        name: "-h",
        takes: false,
    },
    Opt {
        name: "--help",
        takes: false,
    },
    Opt {
        name: "--selftest",
        takes: false,
    },
    Opt {
        name: "--term",
        takes: true,
    },
    Opt {
        name: "--range",
        takes: true,
    },
    Opt {
        name: "--repo",
        takes: true,
    },
];

/// The gate.
pub struct HomePathRangeGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HomePathRangeGate;

impl Gate for HomePathRangeGate {
    fn python(&self) -> &'static str {
        "scripts/lib/home_path_range_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    fn check(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match parse_args(argv, &OPTS, USAGE, HELP, prog) {
            Ok(args) => args,
            Err(report) => return report,
        };
        if args.flag("--selftest") {
            return selftest();
        }
        let repo = args
            .value("--repo")
            .map_or_else(|| cx.root().to_path_buf(), PathBuf::from);
        match (args.value("--term"), args.value("--range")) {
            (Some(term), Some(rev_range)) if !term.is_empty() && !rev_range.is_empty() => {
                check(&repo, term, rev_range)
            }
            _ => Report::usage_error(
                USAGE,
                prog,
                "--term and --range are required (or --selftest)",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm_holds(arm: Arm) {
        let mut failures = Vec::new();
        let mut log = Report::default();
        arm(&mut failures, &mut log).expect("the fixture's git runs");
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
        let report = selftest();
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
        let (repo, base) = Repo::fresh().expect("a fixture");
        let added = repo
            .commit("adds", &[("a.txt", Some(&format!("clean\n{}", leak())))])
            .expect("a commit");
        let report = check(repo.path(), FIXTURE_TERM, &format!("{base}..HEAD"));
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
        let slash = check(repo.path(), "/", &format!("{base}..HEAD"));
        assert_eq!(slash.code, 1);
        assert_eq!(
            slash.stderr,
            "home-path-range FAIL: the term is empty or /, so there is nothing to scan for\n"
        );
        let elsewhere = check(Path::new("/nonexistent"), FIXTURE_TERM, "a..b");
        assert_eq!(elsewhere.code, 1);
        assert!(elsewhere.stderr.starts_with(
            "home-path-range FAIL: git rev-list --reverse --parents a..b failed (128): "
        ));
    }

    #[test]
    fn lines_are_counted_once_per_line() {
        assert_eq!(lines_naming(b"a /h x /h\nb\n/h", b"/h"), 2);
        assert_eq!(lines_naming(b"/h\n/h\n/h\n", b"/h"), 3);
        assert_eq!(lines_naming(b"no match\n", b"/h"), 0);
        assert_eq!(lines_naming(b"", b"/h"), 0);
        assert_eq!(find(b"abcabc", b"c", 3), Some(5));
        assert_eq!(find(b"ab", b"abc", 0), None);
        assert!(is_ledger("docs/.atomic/ledger/segment-0001.json"));
        assert!(!is_ledger("docs/.atomic/ledger/notes.md"));
    }

    #[test]
    fn the_argv_is_read_as_the_script_reads_it() {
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
                "{USAGE}\nhome_path_range_gate.py: error: --term and --range are required (or \
                 --selftest)\n"
            )
        );
        assert_eq!(run(&["--term", "/home/x"]).code, 2);
        assert_eq!(run(&["--term=", "--range", "a..b"]).code, 2);
        let ambiguous = run(&["--r", "x"]);
        assert_eq!(ambiguous.code, 2);
        assert!(ambiguous.stderr.ends_with(
            "home_path_range_gate.py: error: ambiguous option: --r could match --range, --repo\n"
        ));
        let missing = run(&["--term"]);
        assert!(missing
            .stderr
            .ends_with("home_path_range_gate.py: error: argument --term: expected one argument\n"));
        let help = run(&["-h"]);
        assert_eq!((help.code, help.stdout.as_str()), (0, HELP));
        let graded = run(&["--te", "/home/x", "--ra", "a..b"]);
        assert_eq!(graded.code, 1);
        assert!(graded
            .stderr
            .starts_with("home-path-range FAIL: git rev-list --reverse --parents a..b failed"));
    }
}
