#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4392 (no register item) -- a merge carries its parents' work and its conflict resolution, and
nothing else (pre-push gate 0m).

The citation is the round that moved every landing onto the queue (`bx --land`), whose
integrator merges each item onto main; the register item of this gate lives in the operator's
notes, which have no store id.

## The defect

A merge of main into an integration branch was resolved by taking the branch's side of regions
git had merged cleanly: five landed commits of `scripts/run-ci.sh` and part of about twenty-five
crate commits were gone from the tree the next landing carried, and no gate saw it. git records a
merge as a tree and its parents, and nothing in it says the tree holds what the parents brought: a
resolution that drops a side's change is a commit like any other (an "evil merge").

## The rule

A merge M of parents P1 and P2 is compared with git's own merge of the same parents, made again
(`git merge-tree --write-tree P1 P2`, the tree `git show --remerge-diff` compares with): the
re-merge R holds every change either side made that git could merge, and conflict markers where it
could not. Then:

  * a file git merged cleanly is, in M, what it is in R; any other content dropped, changed or
    added something no conflict asked for;
  * in a file with conflict markers, M differs from R only inside the marked regions, whose
    replacement is the resolution;
  * a file whose conflict is not of lines (modified on one side and removed on the other, a
    rename against a rename, a binary) is the resolution as a whole.

Both parents are held at once: a dropped hunk of either side is a difference from R. The policy
that follows (`COMMIT_FORMAT.md`, 3b): a merge carries no change but its conflict resolution, and
a fix the merged tree needs (a generic one side's new caller lacks) is a commit of its own after
the merge.

A refusal names the file, the lines of R the merge does not keep, and the commits of each parent
since the merge base that brought those lines. A merge of more than two parents is not judged,
and says so.

## Interface

    judge(root, merge) -> Verdict                    one merge, against its re-merge
    merges(root, rev_range) -> [sha]                 the merges of a range, oldest first

  python3 scripts/lib/merge_keeps_parents_gate.py --range <base>..<tip>
  python3 scripts/lib/merge_keeps_parents_gate.py --check      the last CHECKED merges of
                                                               origin/main, each judged and timed
  python3 scripts/lib/merge_keeps_parents_gate.py --selftest

Exit codes: 0 no merge carries a change outside its resolution; 1 one does; 2 usage or git
failed.
"""

from __future__ import annotations

import re
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from git_tree import FIXTURE_DATES, Fixture, GitError, git  # noqa: E402

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
REPO_ROOT = Path(__file__).resolve().parents[2]
#: How many commits a finding names for one parent, and how many it reads to find them.
COMMITS_SHOWN = 8
COMMITS_READ = 200
#: How many lines of a finding are shown.
LINES_SHOWN = 6
#: How many of origin/main's merges `--check` judges.
CHECKED = 20
HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
#: A conflict marker opening or closing a region, its run of characters caught: git writes an inner
#: conflict (one inside a recursive merge's virtual base) with a longer run than the region around
#: it, and the two close apart.
OPEN = re.compile(r"^(<{7,})( |$)")
CLOSE = re.compile(r"^(>{7,})( |$)")
POLICY = ("A merge carries its conflict resolution and nothing else; a fix the merged tree needs is "
          "a commit of its own right after the merge, with its own subject.")


def fix_lines(v: Verdict) -> list[str]:
    """How to repair a refused merge: made again, then its adaptation as a commit of its own.
    `git reset --soft` keeps the refused tree, so it repairs nothing."""
    p1, p2, m = v.parents[0][:12], v.parents[1][:12], v.merge[:12]
    files = " ".join(f.path for f in v.findings)
    return [f"to repair {m}: merge again and resolve only the conflicts, then commit what else the "
            "merged tree needs on top:",
            f"    git switch -c <branch> {p1} && git merge {p2}    (resolve the conflicts; commit)",
            f"    git checkout {m} -- {files}",
            "    git commit    (the adaptation, with a subject of its own; review that it drops nothing)",
            "  and rebuild what was on top of the merge onto the new one; git reset --soft keeps the "
            "refused tree and repairs nothing"]


@dataclass
class Finding:
    """A file whose content in the merge is not the re-merge's outside a conflict region."""

    path: str
    #: what it is: "clean" (git merged it), "conflicted" (outside the marked regions), "added" or
    #: "removed" (the path itself)
    kind: str
    #: lines of the re-merge the merge does not keep, and lines the merge holds the re-merge lacks
    dropped: list[str] = field(default_factory=list)
    added: list[str] = field(default_factory=list)
    #: "parent N: <sha> <subject> [Change-Id]" of the commits that brought the dropped lines
    commits: list[str] = field(default_factory=list)


@dataclass
class Verdict:
    merge: str
    parents: list[str]
    remerge: str | None = None
    findings: list[Finding] = field(default_factory=list)
    #: why the merge was not judged, when it was not
    unjudged: str | None = None
    seconds: float = 0.0


def _out(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace")


def remerge(root: Path, p1: str, p2: str) -> tuple[str, set[str]]:
    """git's merge of `p1` and `p2` made again: its tree, and the paths it left in conflict."""
    import subprocess

    from git_tree import clean_env

    done = subprocess.run(["git", "-C", str(root), "merge-tree", "--write-tree", "--name-only", "-z",
                           p1, p2], capture_output=True, env=clean_env(), check=False)
    if done.returncode not in (0, 1):
        raise GitError(f"git merge-tree {p1} {p2} failed (rc={done.returncode}): "
                       f"{done.stderr.decode('utf-8', 'replace').strip()}")
    words = done.stdout.decode("utf-8", "surrogateescape").split("\0")
    conflicted: set[str] = set()
    for word in words[1:]:
        if not word:
            break
        conflicted.add(word)
    return words[0].strip(), conflicted if done.returncode == 1 else set()


def regions(text: str) -> list[tuple[int, int]]:
    """The 1-based line spans, markers included, of the outermost conflict regions of `text`.

    A region closes at the first closing marker of its opening marker's length. A recursive merge's
    virtual base can hold an inner region cut short (its opening marker and no closing one), and a
    count of every marker would leave the outer region open to the end of the file. The `|||||||`
    and `=======` markers inside a region bound nothing this reads, so whatever their length they
    move no span."""
    out: list[tuple[int, int]] = []
    width, start = 0, 0
    for n, line in enumerate(text.split("\n"), 1):
        if not width:
            opened = OPEN.match(line)
            if opened:
                width, start = len(opened.group(1)), n
            continue
        closed = CLOSE.match(line)
        if closed and len(closed.group(1)) == width:
            out.append((start, n))
            width = 0
    return out


def lost_blocks(remerged: str, merged: str) -> tuple[list[str], list[str]]:
    """What a resolution in a file with conflict markers changed outside them: the file the
    re-merge wrote is its clean blocks with a conflict region between each two, and the merge must
    hold every clean block, whole and in order, with anything at all where each region was. The
    blocks are matched first to last, each at its earliest place after the one before (the first at
    the start, the last at the end), which finds a match whenever there is one. Returns the lines
    of the blocks not held, and the lines of the merge around them that are neither theirs nor a
    side's line of a region."""
    lines, held = remerged.split("\n"), merged.split("\n")
    blocks: list[list[str]] = []
    inside: set[str] = set()
    last = 0
    for start, end in regions(remerged):
        blocks.append(lines[last:start - 1])
        inside.update(lines[start - 1:end])
        last = end
    blocks.append(lines[last:])
    places: dict[str, list[int]] = {}
    for i, line in enumerate(held):
        places.setdefault(line, []).append(i)

    def find(block: list[str], at: int) -> int | None:
        if not block:
            return at
        for i in places.get(block[0], ()):
            if i >= at and held[i:i + len(block)] == block:
                return i
        return None

    dropped: list[str] = []
    added: list[str] = []
    at = 0
    for n, block in enumerate(blocks):
        first, final = n == 0, n == len(blocks) - 1
        if first:
            found = 0 if held[:len(block)] == block else None
        elif final:
            tail = len(held) - len(block)
            found = tail if tail >= at and held[tail:] == block else None
        else:
            found = find(block, at)
        if found is None:
            # The block is not held whole: the lines of it the rest of the merge lacks are lost,
            # and the search goes on after the place a later block is found, or at the end.
            later = len(held)
            for nxt in blocks[n + 1:]:
                spot = find(nxt, at) if nxt else None
                if spot is not None:
                    later = spot
                    break
            span = held[at:later]
            dropped += [ln for ln in block if ln not in span]
            added += [ln for ln in span if ln not in block and ln not in inside]
            at = later
            continue
        at = found + len(block)
    return dropped, added


def hunks(root: Path, a: str, b: str, path: str) -> list[tuple[int, int, list[str], list[str]]]:
    """(start, length on `a`'s side, lines removed, lines added) of each hunk of `git diff -U0`."""
    text = _out(root, "diff", "-U0", "--no-color", "--no-ext-diff", "--no-renames", "--minimal",
                a, b, "--", path)
    out: list[tuple[int, int, list[str], list[str]]] = []
    for line in text.split("\n"):
        m = HUNK.match(line)
        if m:
            out.append((int(m[1]), 1 if m[2] is None else int(m[2]), [], []))
        elif out and line.startswith("-") and not line.startswith("--- "):
            out[-1][2].append(line[1:])
        elif out and line.startswith("+") and not line.startswith("+++ "):
            out[-1][3].append(line[1:])
    return out


def _blob(root: Path, rev: str, path: str) -> str | None:
    try:
        return _out(root, "cat-file", "blob", f"{rev}:{path}")
    except GitError:
        return None


def _bringers(root: Path, parents: list[str], bases: list[str], path: str, lines: set[str]) -> list[str]:
    """The commits of each parent since the bases whose own change to `path` added one of
    `lines`, newest first."""
    out: list[str] = []
    wanted = {ln for ln in lines if ln.strip()}
    fmt = "%H%x09%h %s%x09%(trailers:key=Change-Id,valueonly,separator=%x20)"
    for k, parent in enumerate(parents):
        found = 0
        log = _out(root, "log", f"--max-count={COMMITS_READ}", "--no-merges", f"--format={fmt}", parent,
                   *[f"^{b}" for b in bases], "--", path)
        for row in log.splitlines():
            sha, head, cid = (row.split("\t") + ["", ""])[:3]
            added = {ln[1:] for ln in _out(root, "show", "-U0", "--format=", "--no-color", sha, "--", path).split("\n")
                     if ln.startswith("+") and not ln.startswith("+++ ")}
            if wanted & added:
                out.append(f"parent {k + 1}: {head}" + (f" [{cid.strip()}]" if cid.strip() else ""))
                found += 1
                if found == COMMITS_SHOWN:
                    break
    return out


def judge(root: Path, merge: str, clock: Callable[[], float] = time.monotonic) -> Verdict:
    started = clock()
    parents = _out(root, "rev-list", "--parents", "-n", "1", merge).split()[1:]
    verdict = Verdict(merge, parents)
    if len(parents) != 2:
        verdict.unjudged = (f"a merge of {len(parents)} parents; git re-merges two"
                            if len(parents) > 2 else "not a merge")
        return verdict
    bases = _out(root, "merge-base", "--all", *parents).split()
    tree, conflicted = remerge(root, *parents)
    verdict.remerge = tree
    paths = [p for p in _out(root, "diff", "--name-only", "-z", "--no-renames", tree, merge).split("\0") if p]
    for path in paths:
        theirs, ours = _blob(root, tree, path), _blob(root, merge, path)
        if path in conflicted:
            if theirs is None or ours is None or not regions(theirs):
                continue
            dropped, added = lost_blocks(theirs, ours)
            if not dropped and not added:
                continue
            finding = Finding(path, "conflicted")
            outside = [(0, 0, dropped, added)]
        elif theirs is None or ours is None:
            kind = "added" if theirs is None else "removed"
            finding = Finding(path, kind)
            outside = [(1, 0, (theirs or "").split("\n"), [])] if theirs is not None else []
        else:
            finding = Finding(path, "clean")
            outside = hunks(root, tree, merge, path)
            if not outside:
                # A mode, not the lines.
                finding.added.append("(the file's mode)")
        for _, _, minus, plus in outside:
            finding.dropped += minus
            finding.added += plus
        if finding.dropped:
            finding.commits = _bringers(root, parents, bases, path, set(finding.dropped))
        verdict.findings.append(finding)
    verdict.seconds = clock() - started
    return verdict


def merges(root: Path, rev_range: str) -> list[str]:
    return _out(root, "rev-list", "--merges", "--reverse", rev_range).split()


def _shown(lines: list[str]) -> str:
    head = "; ".join(ln.strip()[:60] for ln in lines[:LINES_SHOWN])
    return head + (f"; and {len(lines) - LINES_SHOWN} more" if len(lines) > LINES_SHOWN else "")


def refusal_lines(v: Verdict) -> list[str]:
    out: list[str] = []
    for f in v.findings:
        where = {"clean": "a file git merged without conflict",
                 "conflicted": "outside the conflict regions of the file",
                 "added": "a file git's merge does not have",
                 "removed": "a file git's merge keeps"}[f.kind]
        out.append(f"merge {v.merge[:12]} of {v.parents[0][:12]} and {v.parents[1][:12]}: {f.path}: "
                   f"{where}: it drops {len(f.dropped)} and adds {len(f.added)} line(s) against the "
                   f"re-merge {str(v.remerge)[:12]}")
        if f.dropped:
            out.append(f"    dropped: {_shown(f.dropped)}")
        if f.added:
            out.append(f"    added:   {_shown(f.added)}")
        for c in f.commits:
            out.append(f"    brought by {c}")
    if v.findings:
        out += fix_lines(v)
    return out


def run_range(root: Path, rev_range: str, clock: Callable[[], float] = time.monotonic) -> int:
    started = clock()
    try:
        verdicts = [judge(root, m, clock) for m in merges(root, rev_range)]
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    refused = [v for v in verdicts if v.findings]
    for v in verdicts:
        if v.unjudged:
            print(f"  merge gate: {v.merge[:12]} not judged: {v.unjudged}", file=sys.stderr)
        for line in refusal_lines(v):
            print(f"  {line}", file=sys.stderr)
    took = clock() - started
    if refused:
        print(f"merge gate FAIL: {len(refused)} of {len(verdicts)} merge(s) of {rev_range} carry a change "
              f"outside their conflict resolution ({took:.1f} s). {POLICY}", file=sys.stderr)
        return EXIT_FAIL
    print(f"  merge gate: {len(verdicts)} merge(s) of {rev_range}, each its parents' re-merge and its "
          f"resolution ({took:.1f} s)")
    return EXIT_OK


def run_check(root: Path) -> int:
    """The last CHECKED merges of origin/main, each judged and timed: a survey of what the rule
    says of the history the gate came after."""
    try:
        found = _out(root, "rev-list", "--merges", f"--max-count={CHECKED}", "origin/main").split()
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    refused = 0
    for m in found:
        v = judge(root, m)
        subject = _out(root, "log", "-1", "--format=%s", m).strip()[:60]
        state = "unjudged" if v.unjudged else ("REFUSED" if v.findings else "ok")
        print(f"  {m[:12]} {state:8} {v.seconds:5.1f} s  {subject}")
        for line in refusal_lines(v):
            print(f"      {line}")
        refused += bool(v.findings)
    print(f"merge gate check: {len(found)} merge(s) of origin/main, {refused} refused")
    return EXIT_FAIL if refused else EXIT_OK


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    # The judge times each merge it re-runs; the selftest hands it a clock that stands still, so
    # what it reads of the host is git alone.
    def still() -> float:
        return 0.0

    body = "".join(f"line {n}\n" for n in range(1, 21))

    def edit(text: str, n: int, new: str) -> str:
        lines = text.splitlines(keepends=True)
        lines[n - 1] = new + "\n"
        return "".join(lines)

    with Fixture() as fx:
        root = fx.root

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, "-c", "user.name=fixture", "-c", "user.email=fixture@invalid", *args,
                       env=FIXTURE_DATES).decode().strip()

        base = fx.commit({"a.txt": body, "b.txt": body, "c.txt": body, "d.txt": body, "f.txt": body})
        mine = fx.commit({"a.txt": edit(body, 2, "main"), "c.txt": edit(body, 3, "main"),
                          "d.txt": None, "e.txt": body, "f.txt": edit(body, 4, "main")})
        at(base)
        item = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": edit(body, 15, "item"),
                          "d.txt": edit(body, 9, "item"), "f.txt": None})
        both_c = edit(edit(body, 3, "main"), 15, "item")
        at(mine)
        clean_tree = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": both_c,
                                "e.txt": edit(body, 9, "item"), "f.txt": None})
        clean = merge_of(clean_tree, mine, item)
        v = judge(root, clean, still)
        expect("a merge that is git's own, a rename and a removal resolved, is clean",
               v.findings == [] and v.unjudged is None, refusal_lines(v))

        # Red when a side's change git merged cleanly is dropped and not refused, in either direction.
        v = judge(root, merge_of(item, mine, item), still)
        got = sorted(f.path for f in v.findings)
        expect("taking the item's tree drops the first parent's changes", "a.txt" in got and "c.txt" in got, got)
        lines = refusal_lines(v)
        expect("the refusal names the file, the lines and the first parent's commit that brought them",
               any("a.txt" in ln and "drops 1" in ln for ln in lines)
               and any(ln.strip() == f"brought by parent 1: {mine[:7]} fixture" for ln in lines), lines)
        expect("the refusal says how to merge again and carry the rest in a commit of its own",
               any(ln.strip().startswith(f"git switch -c <branch> {mine[:12]} && git merge {item[:12]}")
                   for ln in lines)
               and any(ln.strip().startswith("git checkout ") and "a.txt" in ln for ln in lines), lines)
        v = judge(root, merge_of(mine, mine, item), still)
        expect("taking the first parent's tree drops the item's changes",
               {"b.txt", "c.txt"} <= {f.path for f in v.findings}, refusal_lines(v))

        # Red when a merge that carries a change of its own passes.
        at(clean_tree)
        v = judge(root, merge_of(fx.commit({"b.txt": edit(edit(body, 2, "item"), 7, "a fix")}), mine, item), still)
        expect("a change of the merge's own in a clean file is refused",
               [(f.path, f.kind, f.added) for f in v.findings] == [("b.txt", "clean", ["a fix"])],
               refusal_lines(v))

        # Red when the resolution of a true conflict is refused, or a change beside it is not.
        at(base)
        p2 = fx.commit({"c.txt": edit(body, 3, "main")})
        at(base)
        i2 = fx.commit({"c.txt": edit(edit(body, 3, "item"), 18, "item too")})
        at(p2)
        resolved = fx.commit({"c.txt": edit(edit(body, 3, "main and item"), 18, "item too")})
        v = judge(root, merge_of(resolved, p2, i2), still)
        expect("a true conflict resolved by hand passes", v.findings == [], refusal_lines(v))
        at(p2)
        lossy = fx.commit({"c.txt": edit(body, 3, "main and item")})
        v = judge(root, merge_of(lossy, p2, i2), still)
        expect("a resolution that also drops a clean hunk of the same file is refused",
               [(f.path, f.kind, f.dropped) for f in v.findings] == [("c.txt", "conflicted", ["item too"])],
               refusal_lines(v))

        # Red when a conflict that is not of lines is not left to its resolution.
        at(base)
        p3 = fx.commit({"a.txt": edit(body, 5, "main")})
        at(base)
        i3 = fx.commit({"a.txt": None})
        for kept in (p3, i3):
            v = judge(root, merge_of(kept, p3, i3), still)
            expect(f"a modify/remove conflict resolved by {'keeping' if kept == p3 else 'removing'} passes",
                   v.findings == [], refusal_lines(v))

        # Red when a range is not read for its merges, or a clean range is refused.
        rc = run_range(root, f"{mine}..{merge_of(item, mine, item)}", still)
        expect("a range holding a dropping merge is refused", rc == EXIT_FAIL, rc)
        expect("a range of clean merges passes", run_range(root, f"{mine}..{clean}", still) == EXIT_OK)
        expect("a range without merges passes", run_range(root, f"{base}..{mine}", still) == EXIT_OK)
        expect("a range git cannot read is usage", run_range(root, "nosuch..alsonot", still) == EXIT_USAGE)
        v = judge(root, mine, still)
        expect("a commit that is no merge is not judged", v.unjudged == "not a merge" and v.findings == [])

    # Red when a region is bounded by a marker of another length. The first text is what a
    # re-merge writes where a side is itself a recursive merge: the diff3 base is a virtual one
    # that holds an inner region cut short, a nine-character opening marker and no closing one.
    cut = ["keep 1", "<<<<<<< ours", "ours", "||||||| merged common ancestors",
           "<<<<<<<<< Temporary merge branch 1", "=======", "theirs", ">>>>>>> theirs", "keep 2",
           "<<<<<<< ours", "second", "=======", "other", ">>>>>>> theirs", "keep 3"]
    got = regions("\n".join(cut))
    expect("a region whose virtual base holds an inner region cut short closes at its own marker",
           got == [(2, 8), (10, 14)], got)
    resolved = ["keep 1", "resolved", "keep 2", "second", "keep 3"]
    lost = lost_blocks("\n".join(cut), "\n".join(resolved))
    expect("its resolution keeps every clean block", lost == ([], []), lost)
    expect("a resolution that drops the clean line between the regions is still refused",
           lost_blocks("\n".join(cut), "\n".join(["keep 1", "resolved", "second", "keep 3"]))[0]
           == ["keep 2"])
    # The CONTROL: markers of one length, and an inner region closed whole, as git writes them.
    plain = ["keep 1", "<<<<<<< ours", "ours", "=======", "theirs", ">>>>>>> theirs", "keep 2",
             "<<<<<<< ours", "|||||||  base", "<<<<<<<<< inner", "=========", ">>>>>>>>> inner",
             "=======", "theirs", ">>>>>>> theirs"]
    got = regions("\n".join(plain))
    expect("CONTROL: regions of one marker length, an inner region whole, are found as before",
           got == [(2, 6), (8, 15)], got)

    # The repository's own history, where this clone holds it: the merge the gate was written for,
    # and four merges that resolved true conflicts and also changed lines git had merged cleanly to
    # fit one side's new code (a generic parameter, a type), a fix that is a commit after the merge.
    history = {"d9332d5d5028c76446e81d08df55428c4448c60d": "dropped", "efd3c1b0c5": "carried",
               "cf51aede9a": "carried", "2180e65caeb9": "carried", "0965b24814b5": "carried"}
    for rev, want in history.items():
        try:
            git(REPO_ROOT, "cat-file", "-e", f"{rev}^{{commit}}")
        except GitError:
            print(f"  selftest -- {rev[:10]} is not in this clone; its case is not judged here")
            continue
        v = judge(REPO_ROOT, rev, still)
        got = "refused" if v.findings else "ok"
        detail = got
        if want == "carried":
            expect(f"{rev[:10]}, a resolution that carries a fix outside its conflicts, is refused "
                   f"({detail})", got == "refused" and all(f.added for f in v.findings),
                   refusal_lines(v))
            continue
        lines = refusal_lines(v)
        expect(f"{rev[:10]} is refused for scripts/run-ci.sh, naming the dropped landed commit ({detail})",
               any(f.path == "scripts/run-ci.sh" for f in v.findings)
               and any("5b0c7f4ed5" in ln for ln in lines), lines)

    print(f"merge gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check(REPO_ROOT)
    if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
        return run_range(Path.cwd(), argv[1])
    print("usage: merge_keeps_parents_gate.py --range <base>..<tip> | --check | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
