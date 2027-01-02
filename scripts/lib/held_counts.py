#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a count of what is owed is held to the one main has, and written nowhere.

A gate that finds what the tree still owes (a holder in the wrong layer, a citation with no anchor, a
fixture with no freshness check) holds it to a number that only falls. Written down, that number is a
second place for what the tree says: two items that each repay one meet in its line, a repayment is
refused until its author lowers it, and main is red wherever the two were not moved together.

So no gate states its number. It COUNTS a tree, by what holds each (`counted` of a module here,
`tree_counts.py`; `Gate::counts` of tools/wz-verify), and this is the one place that compares: the commit a landing puts
on main with main's tip, both counted by the rules of the landing's own checkout. What holds a count is
what is owed, by its name (an item, an atom, a fixture), and one main does not have is refused, with
what to do in place of it, though the landing takes another away: the sum of the two would say nothing,
and the check that names them would be red on main. Where what holds a count is where it lies or how
large it is (`summed`: citations by their file, bytes of copies), what one holds moves to another with
the text, and the sum alone is held. One that fell is said by nothing: the next landing is held to it,
because main's tip is then the tree that has it.

A tree may say why a holder is owed by nobody (`answers`: the `allow` of a census row). Those words let
in a holder main does not have where the landing wrote them. Words main's tree says already were written
of what main has, or had: a row that outlives what it named lets nothing back in, so such a row fails no
check and may wait for the next change of its file.

A gate asked of one tree says its counts and that it has nothing to compare them with (`NO_BASE`).

## A count that must rise

    deploy/counts/pending/<slug>.toml

    [[raise]]
    count = "<gate>/<count>"      # as a refusal prints it
    by    = 1                     # how many main does not have, and no more than that
    why   = "<one line>"

carried by the item that raises it, a holder that only took another name among them. The landing files it into `deploy/counts/raised.toml`
(`--file-pending`, the derive `counts-file` of bx.toml), which nothing else writes and which holds the
rows of ONE landing: filing writes it whole. A row main's table holds already is spent and allows
nothing, whether or not a later landing has written over it, and so does a file under its slug.

    held_counts.py --range <main's tip>..<the commit for main>
    held_counts.py --file-pending     (the landing's derive alone)
    held_counts.py --check
    held_counts.py --selftest

`--range` ends 1 for a count that holds what main's does not, a row that does not read or a landing that cannot be counted, and
2 where main's tip cannot be: that says nothing of the landing. `--check` says what the modules here count
in the checkout's commit and fails where one cannot; the gates of tools/wz-verify are asked the same by the
tests that run them over this repository.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import importlib
import json
import os
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from types import MappingProxyType
from typing import Callable, Iterable, Mapping, NamedTuple

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from tree_counts import NO_BASE, Kept  # noqa: E402

#: The modules here that count: each has `counted(tree, keep) -> Counts` (`tree_counts.py`), and raises
#: where it cannot. The gates of tools/wz-verify that count are asked together (`rust_counts`).
MODULES = ("binary_freshness_lint", "miri_inventory", "reason_citation_gate")
#: The records of what the modules here counted, in the planner's store.
STORE = "tree-counts"

TABLE = "deploy/counts/raised.toml"
PENDING = "deploy/counts/pending"
#: The landing's derive that files the rows, its command, and what bx names the action it runs in (`BX_ACTION`).
FILE_ACTION = "counts-file"
FILE_RUN = "python3 -I scripts/lib/held_counts.py --file-pending"

HEADER = (
    "# The counts the last landing that raised one was allowed to raise (scripts/lib/held_counts.py), and\n"
    "# why. The landing writes this file whole from deploy/counts/pending/; a row on main is spent.\n"
)
#: How many holders of a count a refusal names.
NAMED = 20


class Held(NamedTuple):
    """One count of a tree, as it is compared: `tree_counts.Counts` with whether its sum alone is held, and
    why a holder is owed by nobody, where the tree says so."""

    holders: dict[str, int]
    repair: str
    summed: bool = False
    answers: Mapping[str, str] = MappingProxyType({})

    def answered(self, holder: str, base: Held) -> bool:
        """Whether this tree says of `holder` what `base` does not."""
        return holder in self.answers and self.answers[holder] != base.answers.get(holder)

    def more(self, base: Held) -> dict[str, int]:
        """The holders `base` has fewer of, each with how many more are here."""
        rises = {holder: n - base.holders.get(holder, 0) for holder, n in self.holders.items()}
        return {holder: n for holder, n in rises.items() if n > 0 and (self.summed or not self.answered(holder, base))}

    def past(self, base: Held) -> int:
        """How many of these `base` does not have."""
        if self.summed:
            return max(0, sum(self.holders.values()) - sum(base.holders.values()))
        return sum(self.more(base).values())


class Unreadable(Exception):
    """A tree that cannot be counted, and whether it is the landing's (`landing`) or main's."""

    def __init__(self, said: str, landing: bool) -> None:
        super().__init__(said)
        self.landing = landing


@dataclass(frozen=True)
class Raise:
    slug: str
    count: str
    by: int
    why: str


# -- the rows that allow a rise -----------------------------------------------------------------------------


def read_rows(where: str, text: str, slug: str | None) -> tuple[list[Raise], list[str]]:
    """The rows of a pending file (`slug` is its name) or of the table (`slug` None: each row says its
    own), and why each other is none."""
    from decl_toml import read_decl_toml

    keys = {"count", "by", "why"} | ({"slug"} if slug is None else set())
    try:
        data = read_decl_toml(text)
    except ValueError as err:
        return [], [f"{where}: cannot be read as TOML: {err}"]
    rows = data.get("raise", [])
    if set(data) - {"raise"} or not isinstance(rows, list) or (slug is not None and not rows):
        return [], [f"{where}: holds [[raise]] tables and nothing else"]
    out: list[Raise] = []
    faults: list[str] = []
    for row in rows:
        if not isinstance(row, dict) or set(row) != keys:
            faults.append(f"{where}: a [[raise]] has the keys {', '.join(sorted(keys))}")
            continue
        words = {key: row[key] for key in keys - {"by"}}
        if any(not isinstance(v, str) or not v.strip() or "\n" in v for v in words.values()):
            faults.append(f"{where}: {', '.join(sorted(words))} are each one line of text")
        elif isinstance(row["by"], bool) or not isinstance(row["by"], int) or row["by"] < 1:
            faults.append(f"{where}: `by` is how many more, a whole number from 1")
        else:
            out.append(Raise(slug if slug is not None else row["slug"], row["count"], row["by"], row["why"]))
    return out, faults


def render(rows: list[Raise]) -> str:
    out = [HEADER]
    for row in sorted(rows, key=lambda r: (r.slug, r.count)):
        out.append(f"\n[[raise]]\nslug = {json.dumps(row.slug, ensure_ascii=False)}\n"
                   f"count = {json.dumps(row.count, ensure_ascii=False)}\nby = {row.by}\n"
                   f"why = {json.dumps(row.why, ensure_ascii=False)}\n")
    return "".join(out)


def slug_of(path: str) -> str:
    return path.rsplit("/", 1)[-1].removesuffix(".toml")


def allowed(base, head) -> tuple[list[Raise], list[str]]:
    """The rows the landing `head` brings on `base`, filed or still pending, and what refuses it."""
    faults: list[str] = []
    spent, _ = read_rows(TABLE, base.text(TABLE) or "", None)
    gone = {row.slug for row in spent}
    filed, said = read_rows(TABLE, head.text(TABLE) or "", None)
    faults += said
    rows = [row for row in filed if row.slug not in gone]
    again = sorted({row.slug for row in filed if row.slug in gone and row not in spent})
    was_pending = set(base.glob(f"{PENDING}/*.toml"))
    for path in head.glob(f"{PENDING}/*.toml"):
        if path in was_pending:
            continue
        if slug_of(path) in gone:
            again.append(slug_of(path))
            continue
        found, said = read_rows(path, head.text(path) or "", slug_of(path))
        rows += found
        faults += said
    faults += [f"{PENDING}/{slug}.toml: main's {TABLE} holds a row of this name, which is spent: name the file anew"
               for slug in again]
    return rows, faults


def file_pending(root: Path) -> tuple[list[str], list[str]]:
    """Write the table whole from the pending files of the tree at `root` and delete them: what was
    filed, and what does not read, with which nothing is written."""
    rows: list[Raise] = []
    faults: list[str] = []
    paths = sorted((root / PENDING).glob("*.toml"))
    for path in paths:
        try:
            text = path.read_bytes().decode("utf-8")
        except ValueError as err:
            faults.append(f"{PENDING}/{path.name}: {err}")
            continue
        found, said = read_rows(f"{PENDING}/{path.name}", text, slug_of(path.name))
        rows += found
        faults += said
    if faults or not paths:
        return [], faults
    (root / TABLE).write_bytes(render(rows).encode("utf-8"))
    for path in paths:
        path.unlink()
    return [f"{row.count} may rise by {row.by}: {row.why}" for row in rows], []


# -- counting and comparing ---------------------------------------------------------------------------------


def shortened(names: list[str]) -> list[str]:
    return names[:NAMED] + ([f"and {len(names) - NAMED} more"] if len(names) > NAMED else [])


def judge(base: dict[str, Held], head: dict[str, Held], rows: list[Raise]) -> tuple[list[str], list[str]]:
    """What is said of the landing's counts against main's, and each that holds more than a row allows."""
    said: list[str] = []
    findings: list[str] = []
    for name in sorted({row.count for row in rows} - set(head) - set(base)):
        findings.append(f"a row raises `{name}`, which no gate counts")
    for name, held in sorted(head.items()):
        before = base.get(name, Held({}, ""))
        past = held.past(before)
        if not past:
            continue
        now, was = sum(held.holders.values()), sum(before.holders.values())
        mine = [row for row in rows if row.count == name]
        if past <= sum(row.by for row in mine):
            said.append(f"`{name}` has {past} main does not ({now} here, {was} on main), as allowed: "
                        + "; ".join(row.why for row in mine))
            continue
        more = [f"{holder} ({before.holders.get(holder, 0)} on main, {held.holders[holder]} here"
                + ("; what is said of it is main's" if holder in held.answers and not held.summed else "") + ")"
                for holder in sorted(held.more(before))]
        gone = [holder for holder in sorted(before.holders) if holder not in held.holders]
        allows = f", and the rows allow {sum(row.by for row in mine)}" if mine else ""
        findings.append(f"`{name}`: {past} main does not have ({now} here, {was} on main){allows}. More than main's:\n"
                        + "".join(f"        {line}\n" for line in shortened(more))
                        + (f"      Main's that are gone, which take none of their places: {', '.join(shortened(gone))}.\n"
                           if gone and not held.summed else "")
                        + f"      In place of it: {held.repair}.")
    return said, findings


def module_counts(commits: Iterable[tuple[str, bool]], modules: Iterable[str] = MODULES) -> list[dict[str, Held]]:
    """What the modules here count in each commit, named with whether it is the landing's. It says how
    many parts of each count were made anew, and how long that took."""
    import git_tree
    import plan_store

    asked = [(git_tree.GitTree(ROOT, commit), landing) for commit, landing in commits]
    out: list[dict[str, Held]] = [{} for _ in asked]
    for name in modules:
        began = time.monotonic()
        keep = Kept(plan_store.store(STORE), name)
        for (tree, landing), into in zip(asked, out):
            try:
                counts = importlib.import_module(name).counted(tree, keep)
            except (ValueError, RuntimeError, OSError) as err:
                raise Unreadable(f"{name} cannot count {tree.commit}: {err}", landing) from err
            into.update((f"{name}/{count}", Held(*of)) for count, of in counts.items())
        print(f"held-counts: {name}: {keep.made} of {keep.parts} part(s) counted anew, "
              f"{time.monotonic() - began:.1f} s")
    return out


def rust_counts(base: str, head: str, run: Callable[..., subprocess.CompletedProcess] = subprocess.run
                ) -> tuple[dict[str, Held], dict[str, Held]]:
    """What the gates of tools/wz-verify count in two commits, in one run of one build."""
    done = run(["bash", "scripts/wz-verify.sh", "counts", base, head], cwd=ROOT, capture_output=True, text=True,
               check=False)
    if done.returncode != 0:
        # A read outside a gate's declaration is the landing's own rules at fault, as a tree of the
        # landing's that does not count is; a build that was not made says nothing of either.
        landing = f"cannot count {head}" in done.stderr or " outside its READS" in done.stderr
        raise Unreadable(f"wz-verify counts ended in {done.returncode}: {done.stderr.strip()}", landing)
    try:
        trees = json.loads(done.stdout.strip().splitlines()[-1])
        found = [{f"{gate}/{count}": Held(of["held"], of["repair"], of["summed"], of["answers"]) for gate, counts in trees[commit].items()
                  for count, of in counts.items()} for commit in (base, head)]
    except (IndexError, KeyError, TypeError, AttributeError, ValueError) as err:
        raise Unreadable(f"wz-verify counts printed no counts of the two commits ({err!r})", False) from err
    if not found[1]:
        raise Unreadable("no gate of tools/wz-verify counted", True)
    for line in done.stderr.splitlines():
        if line.startswith("counts: "):
            print(f"held-counts: {line}")
    return found[0], found[1]


def compare(root: Path, base: str, head: str,
            count: Callable[[str, str], tuple[dict[str, Held], dict[str, Held]]]) -> tuple[int, list[str], list[str]]:
    """The exit status, what is said and what refuses the landing of `head` on `base`."""
    import git_tree

    try:
        trees = [git_tree.GitTree(root, rev) for rev in (base, head)]
    except git_tree.GitError as err:
        return 2, [], [f"the two commits cannot be read: {err}"]
    was, now = (tree.commit for tree in trees)
    said = [f"{now} is held to the counts of {was}, main's tip as this push reads it"]
    rows, faults = allowed(*trees)
    try:
        before, after = count(was, now)
    except Unreadable as err:
        return 1 if err.landing or faults else 2, said, faults + [str(err)]
    told, findings = judge(before, after, rows)
    if not faults + findings:
        told.append(f"PASS -- {len(after)} count(s), none with what main's does not have")
    return 1 if faults + findings else 0, said + told, faults + findings


def every_count(base: str, head: str) -> tuple[dict[str, Held], dict[str, Held]]:
    import git_tree

    # The binary reads trees: its own git reads no object directory a caller names, so a commit made only
    # to be read (commit_gates.py) is not there for it, and its tree is.
    trees = [git_tree.GitTree(ROOT, commit).tree for commit in (base, head)]

    def of_the_gates() -> tuple[dict[str, Held], dict[str, Held]]:
        began = time.monotonic()
        found = rust_counts(*trees)
        print(f"held-counts: the gates of tools/wz-verify, both trees counted by their binary: {time.monotonic() - began:.1f} s")
        return found

    # The one thread waits on the gates' program while this one counts.
    with concurrent.futures.ThreadPoolExecutor(1) as beside:
        asked = beside.submit(of_the_gates)
        here = module_counts(((base, False), (head, True)))
        rust = asked.result()
    return {**here[0], **rust[0]}, {**here[1], **rust[1]}


def cmd_range(span: str) -> int:
    base, dots, head = span.partition("..")
    if not (base and dots and head) or head.startswith("."):
        print(f"held-counts: --range takes <main's tip>..<the commit for main>, not {span!r}", file=sys.stderr)
        return 2
    rc, said, findings = compare(ROOT, base, head, every_count)
    for line in said:
        print(f"held-counts: {line}")
    for line in findings:
        print(f"held-counts: {'FAIL' if rc == 1 else 'NOT JUDGED'} -- {line}", file=sys.stderr)
    if rc == 1:
        print(f"held-counts: a count that must rise has a row in {PENDING}/<slug>.toml, with why "
              "(scripts/lib/held_counts.py)", file=sys.stderr)
    return rc


def cmd_check() -> int:
    try:
        counts = module_counts((("HEAD", True),))[0]
    except Unreadable as err:
        print(f"held-counts: FAIL -- {err}", file=sys.stderr)
        return 1
    for name, held in sorted(counts.items()):
        print(f"held-counts: `{name}` is {sum(held.holders.values())}, held by {len(held.holders)}")
    print(f"held-counts: {NO_BASE}")
    return 0


def cmd_file() -> int:
    if os.environ.get("BX_ACTION") != FILE_ACTION:
        print(f"held-counts: --file-pending is the landing's derive `{FILE_ACTION}` alone (bx.toml)", file=sys.stderr)
        return 2
    said, faults = file_pending(ROOT)
    for line in said:
        print(f"held-counts: {line}")
    for line in faults:
        print(f"held-counts: FAIL -- {line}", file=sys.stderr)
    return 1 if faults else 0


# -- selftest -----------------------------------------------------------------------------------------------


def selftest() -> int:
    import git_tree
    from decl_toml import read_decl_toml

    told: list[bool] = []

    def expect(what: str, got: object, want: object) -> None:
        told.append(got == want)
        if got != want:
            print(f"held-counts selftest FAIL: {what}: got {got!r}, want {want!r}")

    def counts(summed: bool = False, **held: dict[str, int]) -> dict[str, Held]:
        return {f"g/{name}": Held(of, "write fewer", summed) for name, of in held.items()}

    def raising(count: str = "g/a", by: object = 1, why: str = "it is needed") -> str:
        return f"[[raise]]\ncount = {json.dumps(count)}\nby = {by}\nwhy = {json.dumps(why)}\n"

    # The comparison. Red when a rise passes, when its new holder is not named, or when one that main has
    # already is laid on the landing.
    said, found = judge(counts(a={"x": 2, "y": 1}), counts(a={"x": 2, "y": 2, "z": 1}), [])
    expect("a count that rose is refused", (said, len(found)), ([], 1))
    expect("with the holders that have more, and the repair", (
        "`g/a`: 2 main does not have (5 here, 3 on main)." in found[0], "y (1 on main, 2 here)" in found[0], "z (0 on main, 1 here)" in found[0],
        "x (" in found[0], "In place of it: write fewer." in found[0]), (True, True, True, False, True))
    # Red when a fall must be written down, or is said.
    expect("one that fell says nothing", judge(counts(a={"x": 2}), counts(a={"x": 1}), []), ([], []))
    # Red when a landing that takes one away and brings another passes by the sum of the two.
    said, found = judge(counts(a={"x": 1, "z": 1}), counts(a={"y": 1, "z": 1}), [])
    expect("one that brings another in place of one it takes is refused", (
        said, len(found), "1 main does not have (2 here, 2 on main)" in found[0], "y (0 on main, 1 here)" in found[0],
        "that are gone, which take none of their places: x." in found[0], "z (" in found[0]),
        ([], 1, True, True, True, False))
    # Red when text that moves between two files is a new debt of the second.
    expect("a summed one that moved to another holder is not", judge(
        counts(True, a={"x": 2, "y": 1}), counts(True, a={"y": 3}), []), ([], []))
    said, found = judge(counts(True, a={"x": 2}), counts(True, a={"y": 3}), [])
    expect("and one whose sum rose is, by what the sum rose", (
        "1 main does not have (3 here, 2 on main)" in found[0], "that are gone" in found[0]), (True, False))
    expect("nor one main has and the landing has not", judge(counts(a={"x": 1}), {}, []), ([], []))
    expect("one main does not have is held to none", len(judge({}, counts(a={"x": 1}), [])[1]), 1)
    many = judge({}, counts(a={f"h{n:02}": 1 for n in range(NAMED + 3)}), [])[1][0]
    expect("a long list is cut and says so", ("h19 (" in many, "h20 (" in many, "and 3 more" in many), (True, False, True))

    def says(why: str | None, summed: bool = False, **held: int) -> dict[str, Held]:
        return {"g/a": Held(held, "write fewer", summed, {} if why is None else {"x": why})}

    # Red when the row of a thing that went lets it back in: main has the row and has no x.
    said, found = judge(says("two facts"), says("two facts", x=2), [])
    expect("what main says already lets nothing in", (
        said, len(found), "2 main does not have" in found[0], "x (0 on main, 2 here; what is said of it is main's)" in found[0]),
        ([], 1, True, True))
    expect("nor one more of what it was said of", len(judge(says("two facts", x=2), says("two facts", x=3), [])[1]), 1)
    expect("what the landing says does", judge(says(None), says("two facts", x=2), []), ([], []))
    expect("in place of what main said too", judge(says("two facts"), says("read anew", x=2), []), ([], []))
    expect("and of no other holder", len(judge(says(None), says("two facts", x=2, y=1), [])[1]), 1)
    expect("nor of a sum", len(judge(says(None, True), says("two facts", True, x=2), [])[1]), 1)
    row = Raise("s", "g/a", 1, "it is needed")
    said, found = judge(counts(a={"x": 1}), counts(a={"x": 2}), [row])
    expect("a row allows as many as it says", (found, "it is needed" in said[0]), ([], True))
    said, found = judge(counts(a={"x": 1}), counts(a={"y": 1}), [row])
    expect("one that only took another name too", (found, "has 1 main does not (1 here, 1 on main)" in said[0]), ([], True))
    # Red when a row allows whatever rises, or another's count.
    said, found = judge(counts(a={"x": 1}), counts(a={"x": 3}), [row])
    expect("and not one more", (said, "the rows allow 1." in found[0]), ([], True))
    expect("nor another count", len(judge(counts(b={}), counts(a={}, b={"x": 1}), [row])[1]), 1)
    expect("a row of no count is refused", judge(counts(b={}), counts(b={}), [row])[1],
           ["a row raises `g/a`, which no gate counts"])

    # The rows.
    for what, text in (("no TOML", "[[raise]"), ("no row", "# nothing\n"), ("another table", raising() + "[x]\n"),
                       ("a key it lacks", raising().replace("why", "because")), ("no more", raising(by=0)),
                       ("no number", raising(by='"1"')), ("no reason", raising(why=" ")),
                       ("a reason of two lines", raising(why="a\nb"))):
        expect(f"a pending file with {what} is refused", tuple(map(len, read_rows("p", text, "s"))), (0, 1))
    expect("the table reads what was written to it", read_rows(TABLE, render([row]), None), ([row], []))
    expect("and may hold none", read_rows(TABLE, HEADER, None), ([], []))

    def brought(base: dict[str, str], head: dict[str, str]) -> tuple[list[Raise], int]:
        rows, faults = allowed(git_tree.MemoryTree(base), git_tree.MemoryTree(head))
        return rows, len(faults)

    pend, table = f"{PENDING}/s.toml", render([row])
    expect("a row allows before the landing filed it", brought({}, {pend: raising()}), ([row], 0))
    expect("and after", brought({}, {TABLE: table}), ([row], 0))
    # Red when a row that has landed allows the next rise.
    expect("one main holds is spent", brought({TABLE: table}, {TABLE: table}), ([], 0))
    expect("nor does a file of its name bring it back", brought({TABLE: table}, {TABLE: table, pend: raising()}), ([], 1))
    expect("filed or not", brought({TABLE: table}, {TABLE: render([Raise("s", "g/a", 2, "more")])}), ([], 1))
    expect("another name does", brought({TABLE: table}, {TABLE: table, f"{PENDING}/t.toml": raising()}),
           ([Raise("t", "g/a", 1, "it is needed")], 0))
    expect("a pending file main holds is spent", brought({pend: raising()}, {pend: raising()}), ([], 0))

    # Two commits. Red when a tree that cannot be counted passes, or main's is laid on the landing.
    fx = git_tree.Fixture()
    base = fx.commit({"a": "1\n"})
    head = fx.commit({"a": "2\n"})

    def by_line(was: str, now: str) -> tuple[dict[str, Held], dict[str, Held]]:
        read = [int(git_tree.GitTree(fx.root, rev).text("a") or 0) for rev in (was, now)]
        return counts(a={"a": read[0]}), counts(a={"a": read[1]})

    rc, said, found = compare(fx.root, base, head, by_line)
    expect("a landing that raises a count is refused", (rc, len(found)), (1, 1))
    expect("and says which two commits were read", (base in said[0], head in said[0]), (True, True))
    expect("the way back passes", compare(fx.root, head, base, by_line)[0], 0)
    carried = fx.commit({pend: raising()})
    expect("one that carries its row passes", compare(fx.root, base, carried, by_line)[0], 0)

    def broken(landing: bool) -> Callable[[str, str], tuple[dict[str, Held], dict[str, Held]]]:
        def count(was: str, now: str) -> tuple[dict[str, Held], dict[str, Held]]:
            raise Unreadable("it does not read", landing)
        return count

    expect("a landing that cannot be counted is refused", compare(fx.root, base, head, broken(True))[0], 1)
    expect("main's tip that cannot is no judgment", compare(fx.root, base, head, broken(False))[0], 2)
    expect("nor is a commit that is not here", compare(fx.root, "0" * 40, head, by_line)[0], 2)

    # The gates of tools/wz-verify.
    def answered(rc: int, out: str, err: str = "") -> tuple[object, bool | None]:
        def run(argv: list[str], **_: object) -> subprocess.CompletedProcess:
            return subprocess.CompletedProcess(argv, rc, out, err)
        try:
            return rust_counts("B", "H", run), None
        except Unreadable as why:
            return None, why.landing

    one = {"g": {"a": {"held": {"x": 1}, "repair": "write fewer", "summed": False, "answers": {"x": "why"}}}}
    size = {"g": {"a": {"held": {"x": 1}, "repair": "write fewer", "summed": True, "answers": {}}}}
    # Red when a count held by its sum is held by its holders, or the other way round.
    expect("their counts are read", answered(0, json.dumps({"B": one, "H": size}) + "\n"),
           (({"g/a": Held({"x": 1}, "write fewer", False, {"x": "why"})}, counts(True, a={"x": 1})), None))
    for key in ("summed", "answers"):
        unsaid = {"g": {"a": {name: of for name, of in one["g"]["a"].items() if name != key}}}
        expect(f"one that does not say its `{key}` is none", answered(0, json.dumps({"B": unsaid, "H": unsaid})),
               (None, False))
    expect("a landing they cannot count is refused", answered(1, "", "counts: g: FAIL -- cannot count H: why"), (None, True))
    expect("a read they do not declare is the landing's", answered(1, "", "gate g read x outside its READS"), (None, True))
    expect("main's is no judgment", answered(1, "", "counts: g: FAIL -- cannot count B: why"), (None, False))
    expect("nor is a build that was not made", answered(2, "", "no binary"), (None, False))
    expect("nor words that are no counts", (answered(0, ""), answered(0, "[]"), answered(0, json.dumps({"B": one}))),
           ((None, False),) * 3)
    expect("no gate that counts is refused", answered(0, json.dumps({"B": {}, "H": {}})), (None, True))

    # Every module named counts. Red when one is renamed or loses its function.
    for name in MODULES:
        module = importlib.import_module(name)
        expect(f"{name} counts", callable(getattr(module, "counted", None)), True)
        # Red when the door also runs the check of the tree this counted: the same sources, read twice.
        expect(f"{name} is asked once at the door", "--check" in getattr(module, "ARM_READS", {}), False)

    # Red when a module's source, or one it imports, can move and its kept counts stay.
    from changed_gate_selftests import LIB_PREFIX, import_closure

    lib = ROOT / LIB_PREFIX
    beside = {LIB_PREFIX + path.name for path in lib.glob("*.py")}
    for name in MODULES:
        closure = import_closure(f"{LIB_PREFIX}{name}.py", lambda rel: (ROOT / rel).read_text(encoding="utf-8"), beside)
        expect(f"{name} is kept by its own source and by what counts in parts",
               {f"{LIB_PREFIX}{name}.py", f"{LIB_PREFIX}tree_counts.py"} <= closure, True)
        # Red when what compares counts, or what it imports, makes every kept count anew.
        expect(f"{name} is not kept by what compares", f"{LIB_PREFIX}held_counts.py" in closure, False)

    # --file-pending, and the landing's derive as bx.toml declares it, in a copy that holds only its declared inputs.
    with tempfile.TemporaryDirectory(prefix="held-counts-") as scratch:
        root = Path(scratch)
        (root / PENDING).mkdir(parents=True)
        (root / TABLE).write_text(render([Raise("old", "g/a", 9, "spent")]), encoding="utf-8")
        held = (root / TABLE).read_text(encoding="utf-8")
        expect("with none pending nothing is written", (file_pending(root), (root / TABLE).read_text(encoding="utf-8")),
               (([], []), held))
        (root / pend).write_text(raising(), encoding="utf-8")
        (root / PENDING / "bad.toml").write_text("x", encoding="utf-8")
        said, faults = file_pending(root)
        expect("one that does not read files nothing", (said, len(faults), (root / pend).exists(),
               (root / TABLE).read_text(encoding="utf-8")), ([], 1, True, held))
        (root / PENDING / "bad.toml").unlink()
        said, faults = file_pending(root)
        # Red when the rows of an earlier landing are kept beside this one's.
        expect("the filing writes this landing's rows alone and takes the files", (len(said), faults,
               (root / TABLE).read_text(encoding="utf-8"), list((root / PENDING).iterdir())), (1, [], table, []))
    declared = read_decl_toml((ROOT / "bx.toml").read_text(encoding="utf-8"))
    action = (declared.get("actions") or {}).get(FILE_ACTION) or {}
    expect("the landing files the rows", FILE_ACTION in ((declared.get("land") or {}).get("derive") or []), True)
    expect("and only where a candidate carries one", (action.get("run"), action.get("when"), action.get("outputs")),
           (FILE_RUN, [f"{PENDING}/*.toml"], [TABLE, f"{PENDING}/*.toml"]))
    with tempfile.TemporaryDirectory(prefix="held-counts-") as scratch:
        root = Path(scratch)
        for path in (path for pattern in action.get("inputs") or [] for path in ROOT.glob(pattern)):
            if path.is_file():
                into = root / path.relative_to(ROOT)
                into.parent.mkdir(parents=True, exist_ok=True)
                into.write_bytes(path.read_bytes())
        (root / PENDING).mkdir(parents=True, exist_ok=True)
        (root / pend).write_text(raising(), encoding="utf-8")
        env = {key: value for key, value in os.environ.items() if key != "BX_ACTION"}

        def filing(**more: str) -> tuple[int, bool]:
            done = subprocess.run([sys.executable, *FILE_RUN.split()[1:]], cwd=root, env={**env, **more},
                                  capture_output=True, text=True, check=False)
            if done.returncode not in (0, 2):
                print(done.stderr, file=sys.stderr)
            return done.returncode, (root / pend).exists()

        expect("run by hand it files nothing", filing(), (2, True))
        expect("the derive files the row on its declared inputs alone", filing(BX_ACTION=FILE_ACTION), (0, False))
    print(f"held-counts selftest: {told.count(True)}/{len(told)} arm(s) pass")
    return 0 if all(told) else 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--range", metavar="BASE..HEAD")
    mode.add_argument("--file-pending", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check:
        return cmd_check()
    return cmd_file() if args.file_pending else cmd_range(args.range)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
