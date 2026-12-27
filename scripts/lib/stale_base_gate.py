#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a commit made on main does not write main's older text back.

    stale_base_gate.py --range A..B           the commits of that range, A being main's tip
    stale_base_gate.py --message FILE TREE    the commit being made: its message, and the tree of its index
    stale_base_gate.py --selftest

## Why

A lane laid its work on a newer main with `git reset --soft origin/main`. The reset moves the parent and leaves the
files, so the commit it made said "from what main is now to what I had": the lane's own work, and the reverse of
every landing since its old base. Nothing conflicts, since no merge is made, and what it takes back compiled
before, so two landings were on their way out of main with no word of it.

## What is judged

A commit whose parent P is main's. X is an older commit of main, and M the paths the commit writes that main moved
from X to P. The commit is one made of X's files where every path of M is nearer to X's text than to P's, in lines
of diff, and at least three quarters of the lines main moved in M from X to P are undone (`MOST`). Lines the lane
wrote itself count to both sides alike, so they do not hide the rest. X is sought in two places:

- the last `BACK` commits of main before P, at each landing that moved a path the commit writes;
- for the commit being made, the reflog of HEAD: where HEAD last moved by `git reset`, the merge base of where it
  stood and where it was put. This one is no guess, and holds where P is on no main this clone has.

A path the commit deletes is not read: a deletion is no older text. Nor is one a landing or a tool writes (`DERIVED`).

## Going back on purpose

A commit that takes a landing back says so: `Supersedes: <Change-Id>` of a commit of main between X and P
(COMMIT_FORMAT.md 3a). The paths that commit touched are then its own to write.

## What it does not say

The second commit of a branch has a parent that is not main's, so only the reflog sees it. A stale base whose own
edits rewrite what main moved is passed over where less than that is undone. Measured on 2026-12-27: of 299
commits on main in 500 landings none was refused, and of 107 landed items laid again on the main they met, 103 were.
"""

from __future__ import annotations

import re
import sys
from collections.abc import Iterable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
from git_tree import Fixture, GitError, git  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
#: How many commits of main before the parent are asked for the base, and at how many landings at most.
BACK, ASKED = 500, 40
#: The share of what main moved that a commit undoes to be refused.
MOST = 0.75
#: What a landing or a tool writes whole, whose text says nothing of who wrote it.
DERIVED = re.compile(r"^(?:out/|docs/\.atomic/|docs/rounds/|vendor/|(?:.*/)?Cargo\.lock$)")
SUPERSEDES = re.compile(r"(?m)^Supersedes: (I[0-9a-f]{40})\s*$")
REFLOG_READ = 200
LANDINGS_SHOWN, PATHS_SHOWN = 6, 6


class Stale(NamedTuple):
    """What a commit takes back: the older commit of main its files are of, the paths, and how many of the lines main
    moved in them it undoes, of how many."""
    base: str
    paths: tuple[str, ...]
    undone: int
    moved: int

    @property
    def share(self) -> float:
        return self.undone / self.moved


def said(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace")


def lines_between(root: Path, a: str, b: str, paths: Iterable[str] = (), *how: str) -> dict[str, int]:
    """The lines added and removed in each path from `a` to `b`. A binary counts as one line each way."""
    made: dict[str, int] = {}
    for row in said(root, "diff", "--numstat", "-z", "--no-renames", *how, a, b, "--", *paths).split("\0"):
        plus, _, rest = row.partition("\t")
        minus, _, path = rest.partition("\t")
        if path:
            made[path] = sum(1 if n == "-" else int(n) for n in (plus, minus))
    return made


def undone(root: Path, base: str, parent: str, tree: str, now: dict[str, int]) -> Stale | None:
    """What `tree` takes back of `base..parent` in the paths of `now`, the lines it changes of `parent`; None where
    one of those main moved is no nearer to `base`."""
    moved = lines_between(root, base, parent, sorted(now))
    if not moved:
        return None
    left = lines_between(root, base, tree, sorted(moved))
    if any(left.get(path, 0) >= now[path] for path in moved):
        return None
    # Of `all` lines main moved, the tree undoes `u` and is `all - u` from the base, both beside its own, so the
    # difference of the two distances is `2u - all`.
    whole = sum(moved.values())
    return Stale(base, tuple(sorted(moved)), (sum(now[p] - left.get(p, 0) for p in moved) + whole) // 2, whole)


def written(root: Path, parent: str, tree: str) -> dict[str, int]:
    """The lines a commit of `tree` on `parent` changes, in the paths that are judged."""
    return {path: n for path, n in lines_between(root, parent, tree, (), "--diff-filter=d").items() if not DERIVED.match(path)}


def named(root: Path, message: str, parent: str) -> set[str]:
    """The paths of the commits of main the message says it supersedes."""
    ids = SUPERSEDES.findall(message)
    if not ids:
        return set()
    asked = [f"--grep=Change-Id: {one}" for one in ids]
    return set(said(root, "log", "--format=", "--name-only", "-z", "--fixed-strings", *asked, parent).split("\0")) - {""}


def of_main(root: Path, parent: str, tree: str, now: dict[str, int]) -> list[Stale]:
    """What `tree` takes back to the commit of main before each landing that moved a path of `now`, the newest first."""
    line = said(root, "rev-list", "--first-parent", "-n", str(BACK + 1), parent).split()
    before = dict(zip(line, line[1:]))
    touched = said(root, "log", "--first-parent", "-n", str(BACK), "--format=%H", parent, "--", *sorted(now)).split()
    stale: list[Stale] = []
    for landing in [one for one in touched if one in before][:ASKED]:
        found = undone(root, before[landing], parent, tree, now)
        if found is None:
            break
        stale.append(found)
    return stale


def judged(root: Path, parent: str, tree: str, message: str, on_main: bool, bases: Iterable[tuple[str, str]] = ()) -> Stale | None:
    """What a commit of `tree` on `parent` takes back without saying so, from the base that undoes the most of main. `bases` are older commits known to be its
    base, each with the commit that was put in its place."""
    now = written(root, parent, tree)
    if now:
        own = named(root, message, parent)
        now = {path: n for path, n in now.items() if path not in own}
    if not now:
        return None
    found = [undone(root, base, onto, tree, lines_between(root, onto, tree, sorted(now))) for base, onto in bases]
    if on_main:
        found += of_main(root, parent, tree, now)
    stale = [one for one in found if one is not None and one.share >= MOST]
    return max(stale, key=lambda one: one.undone, default=None)


def reset_from(root: Path) -> list[tuple[str, str]]:
    """The base of the files HEAD was last put under by `git reset`, and where it was put, where only commits
    followed; empty where HEAD moved otherwise or where the reset went to no newer commit."""
    moves = [row.partition("\t") for row in said(root, "reflog", "show", "-n", str(REFLOG_READ), "--format=%H%x09%gs", "HEAD", "--").splitlines()]
    for (to, _, how), (was, _, _) in zip(moves, moves[1:]):
        if how.startswith("commit"):
            continue
        if not how.startswith("reset:"):
            return []
        try:
            base = said(root, "merge-base", was, to).strip()
        except GitError:
            return []
        return [] if base == to else [(base, to)]
    return []


def landings(root: Path, stale: Stale, parent: str) -> list[str]:
    """The commits of main whose text is taken back, newest first, each with its Change-Id."""
    how = "--format=%h %s%x09%(trailers:key=Change-Id,valueonly,separator=%x20)"
    rows = said(root, "log", "--no-merges", how, f"{stale.base}..{parent}", "--", *stale.paths).splitlines()
    return [f"{subject}  ({change or 'no Change-Id'})" for subject, _, change in (row.partition("\t") for row in rows)]


def shown(rows: Iterable[str], most: int) -> list[str]:
    rows = list(rows)
    return [f"    {row}" for row in rows[:most]] + ([f"    and {len(rows) - most} more"] if len(rows) > most else [])


def refusal(root: Path, what: str, stale: Stale, parent: str) -> list[str]:
    return [f"stale-base: {what} takes main back to {stale.base[:11]} in {len(stale.paths)} of its paths: it undoes "
            f"{stale.undone} of the {stale.moved} lines main moved in them since",
            *shown(stale.paths, PATHS_SHOWN),
            "  what it takes back:",
            *shown(landings(root, stale, parent), LANDINGS_SHOWN),
            "  Files of an older main were committed on a newer one ('git reset --soft' does this). Commit them on",
            f"  {stale.base[:11]} and merge or rebase, so git carries main's changes. If it is meant, the commit says",
            "  'Supersedes: <Change-Id>' of each commit it takes back (COMMIT_FORMAT.md 3a)."]


def range_refusals(root: Path, base: str, head: str) -> list[str]:
    main = set(said(root, "rev-list", "--first-parent", base).split())
    told: list[str] = []
    for row in said(root, "log", "--no-merges", "--format=%H %P", f"{base}..{head}").splitlines():
        commit, *parents = row.split()
        if len(parents) != 1 or parents[0] not in main:
            continue
        stale = judged(root, parents[0], commit, said(root, "log", "-1", "--format=%B", commit), True)
        if stale:
            told += refusal(root, said(root, "log", "-1", "--format=%h (%s)", commit).strip(), stale, parents[0])
    return told


def message_refusals(root: Path, message: str, tree: str, main: str = "refs/remotes/origin/main") -> list[str]:
    parent = said(root, "rev-parse", "HEAD").strip()
    if said(root, "for-each-ref", "--format=%(refname)", main):
        on_main = parent in said(root, "rev-list", "--first-parent", main).split()
    else:
        on_main = False
    stale = judged(root, parent, tree, message, on_main, reset_from(root))
    return refusal(root, "this commit", stale, parent) if stale else []


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
            base, _, head = argv[1].partition("..")
            told = range_refusals(ROOT, base, head)
        elif len(argv) == 3 and argv[0] == "--message":
            told = message_refusals(ROOT, Path(argv[1]).read_text(encoding="utf-8", errors="replace"), argv[2])
        else:
            print("usage: stale_base_gate.py --range A..B | --message FILE TREE | --selftest", file=sys.stderr)
            return 2
    except (GitError, OSError) as err:
        print(f"stale-base: {err}", file=sys.stderr)
        return 2
    print("\n".join(told) if told else "stale-base: no commit takes main back", file=sys.stderr if told else sys.stdout)
    return 1 if told else 0


# -- selftest -----------------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            raise SystemExit(f"stale_base_gate selftest: FAIL {name}: {detail}")

    def text(*edits: tuple[int, str]) -> str:
        rows = [f"line {n}" for n in range(60)]
        for at, row in edits:
            rows[at] = row
        return "\n".join(rows) + "\n"

    change = {name: f"I{digit * 40}" for name, digit in (("a", "a"), ("b", "b"))}
    ours, first, second = (50, "ours"), [(n, f"first {n}") for n in range(5, 9)], [(n, f"second {n}") for n in range(20, 24)]

    with Fixture() as fx:
        root = fx.root

        def says(message: str) -> str:
            """HEAD again with this message."""
            git(root, "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "-c", "user.name=f", "-c", "user.email=f@invalid",
                "commit", "-q", "--amend", "-m", message)
            return said(root, "rev-parse", "HEAD").strip()

        def on(parent: str, files: dict[str, str | None], message: str = "ours") -> str:
            git(root, "checkout", "-q", "-f", "--detach", parent)
            fx.commit(files)
            return says(message)

        old = fx.commit({"a.txt": text(), "b.txt": text(), "c.txt": "c\n", "out/x.txt": text()})
        on(old, {"a.txt": text(*first), "out/x.txt": text(*first)}, f"First landing\n\nChange-Id: {change['a']}")
        tip = said(root, "rev-parse", "HEAD").strip()
        tip = on(tip, {"b.txt": text(*second)}, f"Second landing\n\nChange-Id: {change['b']}")

        def refused(files: dict[str, str | None], message: str = "ours", parent: str = tip) -> list[str]:
            return range_refusals(root, tip, on(parent, files, message))

        # Red when the older text goes by: how two landings were on their way out of main.
        both = refused({"a.txt": text(ours), "b.txt": text(ours)})
        expect("a commit of an older main's files is refused", len(both) > 0 and f"back to {old[:11]} in 2 of its paths" in both[0], both)
        expect("and names each landing it takes back", all(any(change[one] in row for row in both) for one in change), both)
        expect("every line main moved is said undone, and none of the lane's", "undoes 16 of the 16 lines" in both[0], both[0])
        expect("one path of two is enough", refused({"a.txt": text(ours), "c.txt": "d\n"}) != [])

        # Red when a commit that says what it takes back is refused, or when one name covers another's paths.
        for_a, for_b = (f"ours\n\nSupersedes: {change[one]}" for one in ("a", "b"))
        expect("a revert that names its landing passes", refused({"a.txt": text()}, for_a) == [])
        expect("a revert that names another does not", refused({"a.txt": text()}, for_b) != [])
        expect("a landing not named is refused beside one that is",
               "in 1 of its paths" in "".join(refused({"a.txt": text(), "b.txt": text()}, for_a)))

        # Red when work on main as it is, a deletion, or a file the landing writes is taken for older text.
        expect("a change on top of main's passes", refused({"a.txt": text(*first, ours)}) == [])
        expect("a rewrite of what main wrote passes", refused({"a.txt": text(*((n, f"again {n}") for n in range(5, 9)))}) == [])
        expect("a deletion passes", refused({"a.txt": None}) == [])
        expect("a derived file passes", refused({"out/x.txt": text()}) == [])
        expect("half undone passes", refused({"a.txt": text(*first[:2])}) == [])
        quarters = refused({"a.txt": text(*first[:1], ours)})
        expect("three quarters undone is refused", "undoes 6 of the 8 lines" in "".join(quarters), quarters)
        expect("a commit on the older main itself passes", refused({"a.txt": text(ours), "b.txt": text(ours)}, parent=old) == [])

        # A file main took away that comes back whole is main's older text too.
        gone = on(tip, {"c.txt": None}, "Third landing")
        expect("a file main removed does not come back unsaid", range_refusals(root, gone, on(gone, {"c.txt": "c\n"})) != [])

        # The commit being made. Red when the base is not read from the reflog, which knows it where no main is known.
        def made(message: str = "ours", main: str = "refs/no/main") -> list[str]:
            return message_refusals(root, message, said(root, "rev-parse", "HEAD:").strip() if not said(root, "diff", "--cached", "--name-only")
                                    else said(root, "write-tree").strip(), main)

        def reset_onto(how: str) -> None:
            on(old, {"a.txt": text(ours), "b.txt": text(ours)})
            git(root, "reset", "-q", how, tip)

        reset_onto("--soft")
        expect("a soft reset onto a newer main is refused where the commit is made", len(made()) > 0 and old[:11] in made()[0], made())
        expect("unless the message names what it takes back", made(f"ours\n\nSupersedes: {change['a']}\nSupersedes: {change['b']}") == [])
        fx.commit({"c.txt": "d\n"})
        expect("a commit after the reset still knows the base", reset_from(root) == [(old, tip)], reset_from(root))
        reset_onto("--hard")
        expect("a hard reset leaves nothing older", made() == [])
        on(old, {"a.txt": text(ours)})
        git(root, "reset", "-q", "--soft", old)
        expect("a reset that undoes one's own commit has no other base", reset_from(root) == [] and made() == [])
        git(root, "checkout", "-q", "-f", "--detach", tip)
        expect("a checkout after the reset ends it", reset_from(root) == [])

        # Without a reset, by main alone: files copied onto a checkout of it.
        git(root, "update-ref", "refs/heads/known", tip)
        (root / "a.txt").write_text(text(ours), encoding="utf-8")
        git(root, "add", "--", "a.txt")
        expect("older files laid on main are refused where the commit is made", made(main="refs/heads/known") != [])
        expect("where no main is known they are left to the landing", made() == [])

    print(f"stale_base_gate selftest: {cases} cases pass")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
