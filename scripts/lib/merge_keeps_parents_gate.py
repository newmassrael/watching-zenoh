#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4392 (no register item) -- a merge keeps the work of each of its parents (pre-push gate 0m).

The citation is the round that moved every landing onto the queue (`bx --land`), whose
integrator merges each item onto main; the register item of this gate lives in the operator's
notes, which have no store id.

## The defect

A merge of main into an integration branch was resolved by taking the branch's side of files main
alone had changed: five landed commits of `scripts/run-ci.sh` and part of about twenty-five crate
commits were gone from the tree the next landing carried, and no gate saw it. git records a merge
as a tree and its parents, and nothing in it says the tree holds what the parents brought: a
resolution that drops a side's change is a commit like any other (an "evil merge").

## The rule, exact half (refuses)

For a merge M of parents P1..Pn with merge base(s) B: a file that no other parent changed since B
is, in M, what Pk holds. A file Pk changed and the others did not has no conflict to resolve, so
any other content in M is a change no parent made, and the usual one is Pk's change dropped.
Both directions are read: work of the first parent (main, for an integrator's merge) and work of
the item (the second parent) are each held. "Changed" is by path, mode and blob against every
merge base (a file changed against any of them counts as changed, so a criss-cross history is
judged no more strictly than one base), with a rename followed: a file Pk renamed whose old path
another parent changed is that parent's change too, as git's rename-aware merge places it there.

Not refused, reported: a file in M that neither the bases nor any parent holds (a directory
rename moves an added file there), and a file Pk holds whose blob M keeps under another path.

## The rule, other half (reports)

For a file both parents changed, each hunk Pk made since B must survive in M where the other parent
did not change the same lines of B: a hunk of the `git diff -U0 Pk M` that meets a hunk of
`git diff -U0 B Pk` (Pk's lines), where no hunk of `git diff -U0 B other` meets the same lines of B
(widened by one line), is reported as that parent's hunk lost. It is a warning, not a refusal,
until it has been seen on real merges: a resolution that rewrites both sides' lines by hand is
legitimate and reads the same.

## Interface

    judge(root, merge) -> Verdict                    one merge: its drops and its warnings
    merges(root, rev_range) -> [sha]                 the merges of a range, oldest first

  python3 scripts/lib/merge_keeps_parents_gate.py --range <base>..<tip>
  python3 scripts/lib/merge_keeps_parents_gate.py --selftest

Exit codes: 0 no merge of the range drops a parent's change; 1 one does; 2 usage or git failed.
"""

from __future__ import annotations

import re
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from git_tree import Fixture, GitError, git  # noqa: E402

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
#: How many commits a refusal names for one file, newest first.
COMMITS_SHOWN = 5
HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", re.M)

Entry = tuple[str, str]  # (mode, oid)


@dataclass
class Drop:
    """A file in which a merge dropped what one parent changed and no other did."""

    path: str
    parent: int
    #: what the parent holds and what the merge holds (None: no such path)
    held: Entry | None
    merged: Entry | None
    #: "<sha> <subject> [Change-Id]" of the parent's commits since the base that changed the path
    commits: list[str] = field(default_factory=list)


@dataclass
class Verdict:
    merge: str
    parents: list[str]
    bases: list[str]
    drops: list[Drop] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)


def _out(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace")


def tree_of(root: Path, rev: str) -> dict[str, Entry]:
    """Every path of `rev`'s tree, recursively, with its mode and object id."""
    out: dict[str, Entry] = {}
    for rec in _out(root, "ls-tree", "-r", "-z", "--full-tree", rev).split("\0"):
        if not rec:
            continue
        meta, path = rec.split("\t", 1)
        mode, _kind, oid = meta.split()
        out[path] = (mode, oid)
    return out


def renames(root: Path, base: str, side: str) -> dict[str, str]:
    """{new path: old path} of each rename git finds from `base` to `side`."""
    words = _out(root, "diff", "--name-status", "-z", "-M", "--diff-filter=R", base, side).split("\0")
    out: dict[str, str] = {}
    i = 0
    while i + 2 < len(words) and words[i]:
        out[words[i + 2]] = words[i + 1]
        i += 3
    return out


def changed(base: dict[str, Entry], side: dict[str, Entry]) -> set[str]:
    return {p for p in base.keys() | side.keys() if base.get(p) != side.get(p)}


def _commits(root: Path, bases: list[str], parent: str, path: str) -> list[str]:
    fmt = "%h %s%x09%(trailers:key=Change-Id,valueonly,separator=%x20)"
    lines = _out(root, "log", f"--max-count={COMMITS_SHOWN}", f"--format={fmt}", parent,
                 *[f"^{b}" for b in bases], "--", path).splitlines()
    out = []
    for line in lines:
        head, _, cid = line.partition("\t")
        out.append(f"{head} [{cid.strip()}]" if cid.strip() else head)
    return out


def _hunks(root: Path, a: str, b: str, path: str) -> list[tuple[int, int, int, int]]:
    """(start, length) on each side of each hunk of `git diff -U0 a b -- path`; none for a binary
    file."""
    text = _out(root, "diff", "-U0", "--no-color", "--no-ext-diff", "--no-renames", a, b, "--", path)
    return [(int(m[1]), 1 if m[2] is None else int(m[2]), int(m[3]), 1 if m[4] is None else int(m[4]))
            for m in HUNK.finditer(text)]


def _span(start: int, length: int, widen: int = 0) -> tuple[float, float]:
    # An empty side of a hunk is the gap after line `start`.
    lo, hi = (start + 0.5, start + 0.5) if length == 0 else (float(start), float(start + length - 1))
    return lo - widen, hi + widen


def _meet(a: tuple[float, float], b: tuple[float, float]) -> bool:
    return a[0] <= b[1] and b[0] <= a[1]


def lost_hunks(root: Path, base: str, mine: str, other: str, merge: str, path: str) -> list[str]:
    """The lines of `mine` (as "start-end") its change since `base` made that `merge` does not
    keep, where `other` did not change the same lines of the base."""
    ours = _hunks(root, base, mine, path)
    theirs = [_span(a, b, 1) for a, b, _, _ in _hunks(root, base, other, path)]
    kept = [_span(a, b) for a, b, _, _ in _hunks(root, mine, merge, path)]
    out = []
    for a, b, c, d in ours:
        if any(_meet(_span(a, b), t) for t in theirs):
            continue
        if any(_meet(_span(c, d), k) for k in kept):
            out.append(f"{c}-{c + max(d, 1) - 1}")
    return out


def judge(root: Path, merge: str) -> Verdict:
    parents = _out(root, "rev-list", "--parents", "-n", "1", merge).split()[1:]
    if len(parents) < 2:
        return Verdict(merge, parents, [])
    args = ["merge-base", "--all", *parents] if len(parents) == 2 else ["merge-base", "--octopus", *parents]
    done = git_soft(root, *args)
    bases = done.split() if done else []
    verdict = Verdict(merge, parents, bases)
    if not bases:
        verdict.warnings.append(f"{merge[:12]}: its parents share no history, so nothing is judged")
        return verdict
    merged = tree_of(root, merge)
    sides = [tree_of(root, p) for p in parents]
    base_trees = [tree_of(root, b) for b in bases]
    touched = [set().union(*(changed(bt, s) for bt in base_trees)) for s in sides]
    moved = [{dst: src for b in bases for dst, src in renames(root, b, p).items()} for p in parents]
    blobs = {e[1] for e in merged.values()}
    nowhere = sorted(p for p in merged if all(p not in t for t in sides + base_trees))
    for path in nowhere:
        verdict.warnings.append(f"{merge[:12]}: {path} is in the merge and in neither parent nor the "
                                "base (a directory rename moves an added file there)")
    for k, side in enumerate(sides):
        others = set().union(*(touched[j] for j in range(len(sides)) if j != k))
        for path in sorted(changed(side, merged)):
            if path in others or moved[k].get(path) in others or path in nowhere:
                continue
            held, got = side.get(path), merged.get(path)
            if held is not None and got is None and held[1] in blobs:
                verdict.warnings.append(f"{merge[:12]}: {path} of parent {k + 1} is kept under another "
                                        "path of the merge")
                continue
            verdict.drops.append(Drop(path, k, held, got, _commits(root, bases, parents[k], path)))
        if len(parents) != 2:
            continue
        other = parents[1 - k]
        for path in sorted(touched[k] & others):
            if path not in side or path not in merged or side[path] == merged[path]:
                continue
            lines = lost_hunks(root, bases[0], parents[k], other, merge, path)
            if lines:
                verdict.warnings.append(
                    f"{merge[:12]}: {path}: lines {', '.join(lines)} of parent {k + 1} "
                    f"({parents[k][:12]}) changed since the base where parent {2 - k} did not, and "
                    "the merge does not keep them")
    return verdict


def git_soft(root: Path, *args: str) -> str | None:
    try:
        return _out(root, *args)
    except GitError:
        return None


def merges(root: Path, rev_range: str) -> list[str]:
    return _out(root, "rev-list", "--merges", "--reverse", rev_range).split()


def _shown(e: Entry | None) -> str:
    return "no file" if e is None else f"{e[1][:12]}" + ("" if e[0] == "100644" else f" (mode {e[0]})")


def refusal_lines(v: Verdict) -> list[str]:
    out = []
    for d in v.drops:
        others = ", ".join(str(j + 1) for j in range(len(v.parents)) if j != d.parent)
        out.append(f"merge {v.merge[:12]} drops the change of parent {d.parent + 1} "
                   f"({v.parents[d.parent][:12]}) to {d.path}: the parent holds {_shown(d.held)}, the "
                   f"merge holds {_shown(d.merged)}, and parent(s) {others} did not change it since "
                   f"{', '.join(b[:12] for b in v.bases)}")
        for c in d.commits:
            out.append(f"    dropped: {c}")
    return out


def run_range(root: Path, rev_range: str) -> int:
    try:
        found = merges(root, rev_range)
        verdicts = [judge(root, m) for m in found]
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    dropped = 0
    for v in verdicts:
        for w in v.warnings:
            print(f"  merge gate warning: {w}", file=sys.stderr)
        lines = refusal_lines(v)
        dropped += len(v.drops)
        for line in lines:
            print(f"  {line}", file=sys.stderr)
    if dropped:
        print(f"merge gate FAIL: {dropped} file(s) lost a parent's change in a merge of {rev_range}. "
              "Merge again and keep both sides, or restore each file from the parent named.",
              file=sys.stderr)
        return EXIT_FAIL
    print(f"  merge gate: {len(found)} merge(s) of {rev_range}, each keeps what its parents brought")
    return EXIT_OK


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    body = "".join(f"line {n}\n" for n in range(1, 21))
    with Fixture() as fx:
        root = fx.root

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, "-c", "user.name=fixture", "-c", "user.email=fixture@invalid", *args).decode().strip()

        def edit(text: str, n: int, new: str) -> str:
            lines = text.splitlines(keepends=True)
            lines[n - 1] = new + "\n"
            return "".join(lines)

        base = fx.commit({"a.txt": body, "b.txt": body, "c.txt": body, "d.txt": body, "f.txt": body})
        # The first parent changes a, c at line 3, renames d to e and removes f; the item changes b,
        # c at line 15 and d.
        mine = fx.commit({"a.txt": edit(body, 2, "main"), "c.txt": edit(body, 3, "main"),
                          "d.txt": None, "e.txt": body, "f.txt": None})
        at(base)
        item = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": edit(body, 15, "item"),
                          "d.txt": edit(body, 9, "item")})
        both_c = edit(edit(body, 3, "main"), 15, "item")
        at(mine)
        clean_tree = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": both_c, "e.txt": edit(body, 9, "item")})
        clean = merge_of(clean_tree, mine, item)
        v = judge(root, clean)
        expect("a merge that keeps both sides, a rename followed, is clean",
               v.drops == [] and v.warnings == [], (refusal_lines(v), v.warnings))

        # Red when a side's change to a file only it changed is dropped and not refused.
        dropped = merge_of(item, mine, item)
        v = judge(root, dropped)
        got = sorted((d.parent, d.path) for d in v.drops)
        expect("taking the item's tree drops the first parent's files",
               got == [(0, "a.txt"), (0, "f.txt")], got)
        expect("the refusal names the file and the first parent's commit that changed it",
               any("a.txt" in line and "parent 1" in line for line in refusal_lines(v))
               and any(line.strip().startswith("dropped: " + mine[:7]) for line in refusal_lines(v)),
               refusal_lines(v))
        v = judge(root, merge_of(mine, mine, item))
        got = sorted((d.parent, d.path) for d in v.drops)
        expect("taking the first parent's tree drops the item's file", got == [(1, "b.txt")], got)
        expect("a removal brought back is a drop of the removal",
               any(d.path == "f.txt" and d.held is None for d in judge(root, dropped).drops))

        # Red when a resolution of a true conflict is refused.
        at(base)
        p2 = fx.commit({"c.txt": edit(body, 3, "main")})
        at(base)
        i2 = fx.commit({"c.txt": edit(body, 3, "item")})
        at(p2)
        resolved = merge_of(fx.commit({"c.txt": edit(body, 3, "main and item")}), p2, i2)
        v = judge(root, resolved)
        expect("a true conflict resolved by hand is no drop and no warning", v.drops == [] and v.warnings == [],
               (refusal_lines(v), v.warnings))

        # Red when a hunk of one side lost in a file both changed is not reported, or is refused.
        at(mine)
        lossy = merge_of(fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": edit(body, 15, "item"),
                                    "e.txt": edit(body, 9, "item")}), mine, item)
        v = judge(root, lossy)
        expect("a hunk of the first parent lost in a file both changed is a warning, not a refusal",
               v.drops == [] and any("c.txt: lines 3-3 of parent 1" in w for w in v.warnings), (v.drops, v.warnings))

        # Red when a file the merge adds from nowhere is refused.
        at(clean_tree)
        extra = merge_of(fx.commit({"new.txt": body}), mine, item)
        v = judge(root, extra)
        expect("a file in neither parent is a warning", v.drops == [] and len(v.warnings) == 1, (v.drops, v.warnings))

        # Red when a range is not read for its merges, or a clean range is refused.
        git(root, "update-ref", "refs/heads/lands", dropped)
        rc = run_range(root, f"{mine}..{dropped}")
        expect("a range holding a dropping merge is refused", rc == EXIT_FAIL, rc)
        rc = run_range(root, f"{mine}..{clean}")
        expect("a range of clean merges passes", rc == EXIT_OK, rc)
        expect("a range without merges passes", run_range(root, f"{base}..{mine}") == EXIT_OK)
        expect("a range git cannot read is usage", run_range(root, "nosuch..alsonot") == EXIT_USAGE)

    print(f"merge gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
        return run_range(Path.cwd(), argv[1])
    print("usage: merge_keeps_parents_gate.py --range <base>..<tip> | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
