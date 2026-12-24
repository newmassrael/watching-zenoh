// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rule of a push that publishes a home directory: a commit of the pushed range that ADDS a
//! line naming the pusher's home is refused, even when a later commit removes it and the tip is
//! clean.
//!
//! [`judge`] is the rule and its words. Two things run it: `wz-verify home_path_range_gate`, whose
//! selftest holds it on real repositories, and this package's binary, which the push hook runs on
//! every push to the landing queue. The binary is its own package because of where it runs: a push
//! waits for it, and the gates binary is built again at each change of any gate.

use std::collections::{BTreeMap, HashMap, HashSet};

/// `git <args>` in the repository judged: what it printed, or the refusal it ends the rule with.
pub type Git<'g> = &'g dyn Fn(&[&str]) -> Result<Vec<u8>, Raised>;

/// Why the rule could not be judged: a class, and its message.
#[derive(Debug)]
pub struct Raised {
    pub kind: &'static str,
    pub message: String,
}

impl Raised {
    /// The refusal a verdict words: a git that failed.
    pub fn runtime(message: String) -> Raised {
        Raised {
            kind: RUNTIME,
            message,
        }
    }
}

const RUNTIME: &str = "RuntimeError";

const GITLINK_MODE: &str = "160000";

// The append-only ledger is one record across files: the store's main file and the segments its
// frozen entries are sealed into. A commit that moves a line from one to another adds nothing,
// so the ledger's paths are counted together and graded as one, under this name.
pub const LEDGER_MAIN: &str = "docs/.atomic/workspace.atomic.json";
pub const LEDGER_SEGMENTS: &str = "docs/.atomic/ledger/";
pub const LEDGER: &str =
    "the ledger (docs/.atomic/workspace.atomic.json and docs/.atomic/ledger/*.json)";

fn is_ledger(path: &str) -> bool {
    path == LEDGER_MAIN || (path.starts_with(LEDGER_SEGMENTS) && path.ends_with(".json"))
}

/// What a change of `path` is graded under.
fn graded_as(path: &str) -> &str {
    if is_ledger(path) {
        LEDGER
    } else {
        path
    }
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
pub fn lines_naming(data: &[u8], term: &[u8]) -> usize {
    // `judge` refuses an empty term first; every line would name it.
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
struct LineCounter<'g> {
    git: Git<'g>,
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
        let data = (self.git)(&["cat-file", "blob", oid])?;
        self.blobs_read += 1;
        let count = lines_naming(&data, &self.term);
        self.memo.insert(oid.to_string(), count);
        Ok(count)
    }
}

/// `(path, old_oid, new_oid)` for each blob `commit` changes against `parent`.
fn changed_blobs(
    git: Git<'_>,
    parent: Option<&str>,
    commit: &str,
) -> Result<Vec<(String, String, String)>, Raised> {
    let mut args = vec!["diff-tree", "-r", "-z"];
    if parent.is_none() {
        args.push("--root");
    }
    args.extend(["--no-renames", "--no-commit-id", "--diff-filter=ACMRT"]);
    args.extend(parent);
    args.push(commit);
    let out = git(&args)?;
    let fields: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let mut rows = Vec::new();
    for [meta, path] in fields.as_chunks::<2>().0 {
        let meta = String::from_utf8_lossy(meta);
        let path = String::from_utf8_lossy(path).into_owned();
        let Some(meta) = meta.strip_prefix(':') else {
            continue;
        };
        let words: Vec<&str> = meta.split_whitespace().collect();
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
pub struct Finding {
    pub commit: String,
    pub path: String,
    pub before: usize,
    pub after: usize,
}

/// `(commits, blobs_read, findings)` for `rev_range`.
pub fn grade_range(
    git: Git<'_>,
    term: &str,
    rev_range: &str,
) -> Result<(usize, usize, Vec<Finding>), Raised> {
    let mut counter = LineCounter {
        git,
        term: term.as_bytes().to_vec(),
        memo: HashMap::new(),
        blobs_read: 0,
    };
    let listed = git(&["rev-list", "--reverse", "--parents", rev_range])?;
    let listed = String::from_utf8_lossy(&listed);
    let lines: Vec<&str> = listed.lines().collect();
    let mut findings = Vec::new();
    for line in &lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((commit, parents)) = words.split_first() else {
            continue;
        };
        let parents: Vec<Option<&str>> = if parents.is_empty() {
            vec![None]
        } else {
            parents.iter().copied().map(Some).collect()
        };
        // A path is this commit's own addition only if the count rose over every parent: a path
        // equal to one parent's blob is absent from that parent's diff and drops out. It is
        // dropped before a blob of it is read: in a merge of main those are every file main moved.
        let changed = parents
            .into_iter()
            .map(|parent| changed_blobs(git, parent, commit))
            .collect::<Result<Vec<_>, _>>()?;
        let mut everywhere: HashSet<&str> = changed[0].iter().map(|c| graded_as(&c.0)).collect();
        for rows in &changed[1..] {
            let here: HashSet<&str> = rows.iter().map(|c| graded_as(&c.0)).collect();
            everywhere.retain(|path| here.contains(path));
        }
        let mut per_parent: Vec<BTreeMap<String, (usize, usize)>> = Vec::new();
        for rows in &changed {
            let mut raised_here = BTreeMap::new();
            // A ledger file the commit leaves alone counts the same on both sides, so the
            // ledger's change is the sum over the ledger files it changed.
            let mut ledger = (0, 0);
            for (path, old_oid, new_oid) in rows {
                if !everywhere.contains(graded_as(path)) {
                    continue;
                }
                let (before, after) = (counter.count(old_oid)?, counter.count(new_oid)?);
                if is_ledger(path) {
                    ledger.0 += before;
                    ledger.1 += after;
                } else if after > before {
                    raised_here.insert(path.clone(), (before, after));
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

/// What the rule says of a range: what it prints on each stream, and its exit code.
#[derive(Debug, Default)]
pub struct Verdict {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
}

impl Verdict {
    fn refused(message: &str) -> Verdict {
        Verdict {
            stderr: format!("{message}\n"),
            code: 1,
            ..Verdict::default()
        }
    }
}

/// The rule over the commits of `rev_range`, for the home directory `term`.
///
/// # Errors
/// [`Raised`]: git could not be started. A git that ran and failed is a refusal of the verdict.
pub fn judge(git: Git<'_>, term: &str, rev_range: &str) -> Result<Verdict, Raised> {
    if term.is_empty() || term == "/" {
        return Ok(Verdict::refused(
            "home-path-range FAIL: the term is empty or /, so there is nothing to scan for",
        ));
    }
    let (commits, blobs, findings) = match grade_range(git, term, rev_range) {
        Ok(graded) => graded,
        Err(raised) if raised.kind == RUNTIME => {
            return Ok(Verdict::refused(&format!(
                "home-path-range FAIL: {}",
                raised.message
            )))
        }
        Err(raised) => return Err(raised),
    };
    let mut verdict = Verdict {
        stdout: format!(
            "  home-path-range: {commits} commit(s) in {rev_range}, {blobs} blob version(s) \
             counted, {} added home-path file(s)\n",
            findings.len()
        ),
        ..Verdict::default()
    };
    if findings.is_empty() {
        return Ok(verdict);
    }
    for f in &findings {
        let short: String = f.commit.chars().take(12).collect();
        verdict.stderr.push_str(&format!(
            "    {short} {}: {} -> {} line(s) naming this home\n",
            f.path, f.before, f.after
        ));
    }
    verdict.stderr.push_str(concat!(
        "  home-path-range FAIL: a pushed commit ADDS a line naming this home directory.\n",
        "    A later commit that removes it does not help: the blob of this commit is sent\n",
        "    too, origin is public, and a push does not un-publish. Rewrite the unpushed\n",
        "    commits so that none of them carries the line, then push.\n"
    ));
    verdict.code = 1;
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_path_lines_are_counted_once_per_line() {
        assert_eq!(lines_naming(b"a /h x /h\nb\n/h", b"/h"), 2);
        assert_eq!(lines_naming(b"/h\n/h\n/h\n", b"/h"), 3);
        assert_eq!(lines_naming(b"no match\n", b"/h"), 0);
        assert_eq!(lines_naming(b"", b"/h"), 0);
        assert_eq!(lines_naming(b"anything\n", b""), 0);
        assert_eq!(find(b"abcabc", b"c", 3), Some(5));
        assert_eq!(find(b"ab", b"abc", 0), None);
        assert!(is_ledger("docs/.atomic/ledger/segment-0001.json"));
        assert!(!is_ledger("docs/.atomic/ledger/notes.md"));
    }

    /// git with one commit whose change of `path` takes a blob of `before` lines naming the home
    /// to one of `after`.
    fn one_commit(
        path: &'static str,
        before: usize,
        after: usize,
    ) -> impl Fn(&[&str]) -> Result<Vec<u8>, Raised> {
        move |args| {
            Ok(match args {
                ["rev-list", ..] => b"c1c1c1c1c1c1c1 p0\n".to_vec(),
                ["diff-tree", ..] => format!(":100644 100644 aaa bbb M\0{path}\0").into_bytes(),
                ["cat-file", "blob", "aaa"] => "/h/x\n".repeat(before).into_bytes(),
                ["cat-file", "blob", "bbb"] => "/h/x\n".repeat(after).into_bytes(),
                other => return Err(Raised::runtime(format!("{other:?}"))),
            })
        }
    }

    #[test]
    fn home_path_judge_names_the_commit_that_raises_the_count() {
        let refused = judge(&one_commit("a.txt", 1, 2), "/h", "p0..c1").expect("git runs");
        assert_eq!(refused.code, 1);
        assert_eq!(
            refused.stdout,
            "  home-path-range: 1 commit(s) in p0..c1, 2 blob version(s) counted, 1 added \
             home-path file(s)\n"
        );
        assert!(refused
            .stderr
            .starts_with("    c1c1c1c1c1c1 a.txt: 1 -> 2 line(s) naming this home\n"));
        let kept = judge(&one_commit("a.txt", 2, 2), "/h", "p0..c1").expect("git runs");
        assert_eq!((kept.code, kept.stderr.as_str()), (0, ""));
        let ledger = judge(&one_commit(LEDGER_MAIN, 0, 1), "/h", "p0..c1").expect("git runs");
        assert!(ledger.stderr.contains(LEDGER), "{}", ledger.stderr);
    }

    /// A merge raises `both.txt` over its two parents, and each parent moved a file of its own and
    /// one of the ledger's: a blob of those is one the rule has no use for.
    #[test]
    fn home_path_merge_reads_no_blob_only_one_parent_moved() {
        let row =
            |old: &str, new: &str, path: &str| format!(":100644 100644 {old} {new} M\0{path}\0");
        let git = |args: &[&str]| {
            Ok(match args {
                ["rev-list", ..] => b"c1c1c1c1c1c1c1 p1 p2\n".to_vec(),
                ["diff-tree", .., "p1", _] => {
                    (row("a1", "b2", "theirs.txt") + &row("a3", "b4", "both.txt")).into_bytes()
                }
                ["diff-tree", .., "p2", _] => (row("a5", "b6", LEDGER_MAIN)
                    + &row("a7", "b8", "ours.txt")
                    + &row("a9", "b4", "both.txt"))
                    .into_bytes(),
                ["cat-file", "blob", "a3"] => b"clean\n".to_vec(),
                ["cat-file", "blob", "a9"] => b"/h/x\n".to_vec(),
                ["cat-file", "blob", "b4"] => b"/h/x\n/h/y\n".to_vec(),
                other => return Err(Raised::runtime(format!("{other:?}"))),
            })
        };
        let (commits, blobs, findings) = grade_range(&git, "/h", "p1..c1").expect("three blobs");
        assert_eq!((commits, blobs), (1, 3));
        assert_eq!(
            findings,
            [Finding {
                commit: "c1c1c1c1c1c1c1".into(),
                path: "both.txt".into(),
                before: 1,
                after: 2,
            }]
        );
    }

    #[test]
    fn home_path_judge_refuses_what_it_cannot_read() {
        for term in ["", "/"] {
            let empty = judge(&one_commit("a.txt", 0, 0), term, "p0..c1").expect("no git is asked");
            assert_eq!(empty.code, 1);
            assert!(empty.stderr.contains("nothing to scan for"));
        }
        let failed: Git<'_> = &|_| Err(Raised::runtime("git rev-list failed (128): bad".into()));
        let failed = judge(failed, "/h", "p0..c1").expect("a git that failed is a verdict");
        assert_eq!(
            (failed.code, failed.stderr.as_str()),
            (1, "home-path-range FAIL: git rev-list failed (128): bad\n")
        );
        let absent: Git<'_> = &|_| {
            Err(Raised {
                kind: "FileNotFoundError",
                message: "no git".into(),
            })
        };
        assert!(judge(absent, "/h", "p0..c1").is_err());
    }
}
