#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the forms of the queue's open items, compiled at the queue's tip.

    queue_forms.py --start           start a judgment apart from the caller, and end
    queue_forms.py --ask             judge now, and wait for it
    queue_forms.py --judge <commit>  the judging, asked by --ask of the copy of main at that commit
    queue_forms.py --watch <item>    wait here until the item is red and nobody was told: say it, exit 5
    queue_forms.py --watch           the same of every item, one that landed among them, and of main: for who hands a
                                     red on to whose it is
    queue_forms.py --selftest

## Why

Two items that change no line of each other merge without a conflict and may not compile together:
one takes a method away and the other adds a call of it, or each adds the same import at a place of its
own. Neither author's build shows it, and git does not. The compile of main's forms (postsubmit_forms.py) does, once
the second item has landed and main is red with it.

## What is judged

The queue's tip, not an item: main, and every open item merged onto it in the queue's order as the
integrator merges them (land_preflight.py's merges, drivers and refusals). The forms are asked
and compiled by leg_forms.judged_span: the first leg_forms.LAND_FIRST of the
change from the tip that was judged last to the tip with the items submitted since. So a run asks for the
new items' forms alone, over everything ahead of them, and items submitted while one runs are judged
together by the next. An item that conflicts is left out and is the queue's to return; one known red is
left out too, so what is submitted after it is judged by itself, unless it carries the red one's commit.

A red form is narrowed to the item it starts failing at: compiled at the tip without the new items, and
where it compiles there, at the tips between, half of them left at each step. A form its package or
features are not there for yet has nothing to fail. One that fails without the new items is main's or an
earlier item's, and is said beside them and charged to none.

What the landing writes after the merge is not in this tree. Where an item changes what the generator of
out/** reads, a form may fail for the generated code it lacks, so a red there is no verdict.

## What it does with a red

It says so, and nothing else: the item stays in the queue, and its owner decides. The verdicts are one
file of the clone, <common git directory>/wz-queue-forms/verdicts.json, which --watch and
`postsubmit_forms.py --show` read: scripts/land.sh --wait watches it beside the item's end, and scripts/land.sh --status
shows what it says of main and of the open items. A
red is told once: who waits again after it waits for the item's end.

A form that fails is said the moment it ends (`judge`, 'early'), with the items new at the tip: the others of a run may
take an hour more, and whose it is is asked after them. Who waits for any item is told then, and again once that is known.

A wait for an item ends when it lands, and most land before their verdict: of 431 landings in the two days to
2026-12-25, 277, and none of the 8 reds main took in was told to anyone, while four lanes looked for the cause of one of
them. So a red that outlives the queue is kept as main's (`main_reds`), with the item it came in by where that is known.
It is said by `--watch` with no item, to whoever hands reds on, and at the end of each preflight (`land_preflight.main_red`),
to a lane that meets it: neither refuses anything. Each judging ends by compiling main's red forms at main again
(`asked_again`), and one that compiles there is main's red no more.

A red is of the files its compile read. It is kept with them and the commit it was seen at (`noted`), and once a landing moves
one of them it says nothing of main: whoever reads it is told so, it counts as no red, and the next judging asks it before the
queue's items. One whose files did not move is not asked again, since its answer is the one that is known.

No verdict of the queue waits for this one. scripts/land.sh starts it once an item is submitted and ends.
One runs at a time in a clone, and one more waits for it, which reads the queue when its turn comes, so
an item is never missed and a third call has nothing to add. The units ask for the lowest band of the
fleet (BX_PRIORITY), below the integrator's judgment.

The judging is main's own code. A submission's worktree moves to another commit as soon as the next item is made in
it, and a judgment may wait an hour for its turn. So what is started there says when it is loaded (`started`),
reads nothing of that tree after it, and hands the judging to a worktree of its own, moved to main (`preflight.own_copy`, locked so
that no sweep takes it). Main is read again once the queue is: an item that landed in between is in neither, and
the judging then ends 7 and is asked again at the main that holds it.

The tip is a commit of the clone under refs/wz/queue-forms/tip, moved by each run and pushed nowhere: bx
sends a commit of the repository, and one no ref names is git's to throw away.

Exit codes: 0 answered, or started; 2 usage, or the queue or git could not be read; 5 (--watch) the item
is red; 7 (--judge) main is no longer that commit. A red found by --ask is data and exits 0.
"""

from __future__ import annotations

import argparse
import contextlib
import dataclasses
import io
import itertools
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, Container, Iterator, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import land_preflight as preflight  # noqa: E402
from apart import loaded, started  # noqa: E402
import lane_graph  # noqa: E402
import leg_forms  # noqa: E402
import preflight_shapes  # noqa: E402, F401 -- leg_forms reads it later, when the checkout may have moved
import row_table  # noqa: E402, F401 -- as above
import tool_memory  # noqa: E402
from git_tree import FIXTURE_COMMIT_ENV, Fixture, GitError, GitTree, git, repo_env, scratch_objects  # noqa: E402
from land_preflight import Queued  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
#: What the selftest reads of the tree (changed_gate_selftests.py): the toolchain of the compiler it starts. Declared so
#: that a landing which changes a module this one imports runs it first. One gave `land_preflight._touched` another
#: argument and changed nothing here, and what judges a form that broke ended in a TypeError on main.
ARM_READS = {"--selftest": ("rust-toolchain.toml", "scripts/host-bench/opcount_agree.py")}
EXIT_OK, EXIT_USAGE, EXIT_RED, EXIT_MOVED = 0, 2, 5, 7
#: The directory of the verdicts in the clone's common git directory, and its files.
HOME = preflight.MAIN_RED[0]
VERDICTS, LOG, RUNNING, WAITING, TOLD = "verdicts.json", "log", "running.lock", "waiting.lock", "told"
#: The name of the worktree the judge runs in (`preflight.own_copy`). scripts/land.sh asks its `--watch`.
COPY = "queue-forms"
#: How often a judgment is asked again for a main that moved under it.
TRIES = 5
#: Where the clone keeps main as this reads it, and the tip it compiled last.
MAIN_REF, TIP_REF = "refs/wz/queue-forms/main", "refs/wz/queue-forms/tip"
#: The band a judgment that holds no landing asks for: the lowest of the fleet's registry, which waits for every other
#: and which any caller may ask for (bx RFC 0114). A word the registry does not name is run at its default band, beside
#: the landings' own derives, and only a line of the run's output says so.
BAND = "measurement"
#: The seconds the merges of a whole queue are given: a merge that derives a file takes 11 to 14 s.
MERGE_SECS = 600.0
#: How long the verdict of an item no longer open is kept, for who waits late.
KEEP_SECS = 3 * 86400
#: How often --watch reads the clone's file.
WATCH_SECS = 5.0
PASSED, RED, UNJUDGED = "passed", "red", "unjudged"


class Step(NamedTuple):
    """An item merged onto the tip, and the tip it makes."""

    item: Queued
    commit: str


@dataclasses.dataclass
class Stacked:
    base: str
    #: the tip of the items already judged, then the new ones one by one
    start: str
    new: list[Step] = dataclasses.field(default_factory=list)
    #: an open item that is not in the tip, and why
    out: dict[str, str] = dataclasses.field(default_factory=dict)
    #: git's pack of the commits made here
    pack: bytes = b""

    @property
    def tip(self) -> str:
        return self.new[-1].commit if self.new else self.start


def home(root: Path) -> Path:
    common = git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip()
    return Path(common) / HOME


def read(at: Path) -> dict:
    """The verdicts kept at 'at'; none where the file is missing or is not one this wrote."""
    try:
        doc = json.loads((at / VERDICTS).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        doc = {}
    if not isinstance(doc, dict) or doc.get("v") != 1 or not isinstance(doc.get("items"), dict):
        return {"v": 1, "items": {}, "before": []}
    return doc


def keep(at: Path, doc: dict) -> None:
    made = at / f"{VERDICTS}.{os.getpid()}.tmp"
    made.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    os.replace(made, at / VERDICTS)
    made.write_text(json.dumps([red._asdict() for red in known_reds(doc)], indent=1) + "\n", encoding="utf-8")
    os.replace(made, at / preflight.MAIN_RED[1])
    # Written before the reds had a commit, and read by a worktree that has not merged main since: they were said as today's there.
    (at / "main-red").unlink(missing_ok=True)


def known_reds(doc: dict) -> list[preflight.KnownRed]:
    """Main's red forms as who reads them is told of them."""
    return [preflight.KnownRed(name, main_lines({"main": {name: told}}), told.get("seen", ""), told.get("reads"))
            for name, told in sorted(doc.get("main", {}).items(), key=lambda t: (t[1]["since"], t[0]))]


def stale_reds(root: Path, doc: dict, main: str) -> dict[str, str]:
    """Those of main's red forms that say nothing of `main`, each with the line that says so."""
    return {red.unit: preflight.moved_line(red) for red in known_reds(doc) if preflight.reads_moved(root, red, main)}


def reads_of(root: Path, form: leg_forms.Form, commit: str) -> list[str] | None:
    """What the form's compile reads at `commit`, as patterns; every file where that cannot be said, None where the form or the
    commit is not there."""
    try:
        tree = GitTree(root, commit)
        there = at_tree(form, tree)
        if there is None:
            return None
        read = leg_forms.reads(there, tree)
        return leg_forms.patterns(tree.entries, read.files, read.links, set())
    except leg_forms.Unread:
        return ["**"]
    except GitError:
        return None


def form_of(told: dict) -> leg_forms.Form:
    return leg_forms.Form(**{k: tuple(v) if isinstance(v, list) else v for k, v in told["form"].items()})


def noted(root: Path, doc: dict) -> dict:
    """The verdicts 'doc' with what each of main's red forms reads where it was last seen red."""
    out = {}
    for name, told in doc.get("main", {}).items():
        seen = told["red_at"] or told.get("tip", "")
        if seen and told.get("seen") != seen:
            told = {**told, "seen": seen, "reads": reads_of(root, form_of(told), seen)}
        out[name] = told
    return {**doc, "main": out}


# -- the tip ----------------------------------------------------------------------------------------


def stack(root: Path, base: str, queue: list[Queued], known: dict[str, dict], clock: Callable[[], float]) -> Stacked:
    """The open items merged onto 'base', those 'known' judged first and the new ones after them, each in
    the queue's order. The commits are made in a scope of their own; 'pack' carries them out."""
    judged = [i for i in queue if known.get(i.id, {}).get("commit") == i.commit and known[i.id]["state"] == PASSED]
    red = [i for i in queue if known.get(i.id, {}).get("commit") == i.commit and known[i.id]["state"] == RED]
    got = Stacked(base, base, out={i.id: "it is known red" for i in red})
    rows: dict[str, list[str]] = {}
    with scratch_objects(root):
        merge = preflight.merging(root, base, preflight.checkout_land_merges(root), clock() + MERGE_SECS, clock, rows)
        tip = base
        here = preflight._commits_here(root, (i.commit for i in queue))
        for new, items in ((False, judged), (True, [i for i in queue if i not in judged and i not in red])):
            for item in items:
                if item.commit not in here:
                    got.out[item.id] = f"its commit {item.commit[:12]} is not in this clone"
                    continue
                if preflight._is_ancestor(root, item.commit, tip):
                    made = tip
                else:
                    tree, met = merge(tip, item.commit)
                    if met:
                        got.out[item.id] = f"it conflicts with what is ahead of it on {', '.join(sorted(met))}"
                        continue
                    made = git(root, "commit-tree", tree, "-p", tip, "-p", item.commit, "-m", f"queue tip {item.id}",
                               env=preflight.TRIAL_COMMIT_ENV).decode("ascii").strip()
                tip = made
                if new:
                    got.new.append(Step(item, made))
                else:
                    got.start = made
        if tip != base:
            known_to_git = "".join(f"^{c}\n" for c in [base, *(i.commit for i in queue if i.id not in got.out)])
            got.pack = subprocess.run(["git", "-C", str(root), "pack-objects", "--revs", "--stdout", "-q"],
                                      input=f"{tip}\n{known_to_git}".encode(), stdout=subprocess.PIPE, check=True,
                                      env=repo_env(root)).stdout
    return got


def name_tip(root: Path, stacked: Stacked) -> None:
    """The tip and the commits under it in the clone's own objects, named by TIP_REF."""
    if stacked.pack:
        subprocess.run(["git", "-C", str(root), "unpack-objects", "-q"], input=stacked.pack, check=True,
                       env=repo_env(root), stdout=subprocess.DEVNULL)
    git(root, "update-ref", TIP_REF, stacked.tip)


# -- whose a red is ---------------------------------------------------------------------------------


def at_tree(form: leg_forms.Form, tree: GitTree) -> leg_forms.Form | None:
    """The form as 'tree' names its package, or None where the tree has no such package or features."""
    space = lane_graph.workspaces(tree).get(form.root)
    if space is None:
        return None
    for key, package in space.packages.items():
        if package.name != form.package or not package.member or not package.dirs:
            continue
        model = lane_graph.feature_model(tree.text(f"{package.dirs[0]}/Cargo.toml") or "",
                                         tree.text(f"{form.root}/Cargo.toml" if form.root else "Cargo.toml") or "")
        if model is not None:
            has = set(model.features) | {d.name for d in model.deps if d.optional}
            if any("/" not in f and f not in has for f in form.features):
                return None
        if form.run and form.run not in {f.run for f in leg_forms.shipped_forms(tree, form.root, space)}:
            return None
        return dataclasses.replace(form, key=key)
    return None


def compiled(root: Path, commit: str, asked: list[leg_forms.Form], run) -> dict[str, bool | None]:
    """Whether each form compiles at 'commit', None where it was not measured."""
    tree = GitTree(root, commit)
    there = {f.unit_id(): at_tree(f, tree) for f in asked}
    units = [f for f in there.values() if f is not None]
    out: dict[str, bool | None] = {name: True for name, f in there.items() if f is None}
    if units:
        ran = run(root, commit, [leg_forms.unit(f, tree) for f in units])
        broke = {f.unit_id() for _, f, _ in leg_forms.failed([(0, f, 0) for f in units], ran)}
        for f in units:
            name = f.unit_id()
            out[name] = False if name in broke else True if ran.results.get(name, {}).get("exit") == 0 else None
    return out


def starts_failing(root: Path, tips: list[str], red: list[leg_forms.Form], run) -> dict[str, tuple[int, int]]:
    """For each form red at the last of 'tips': the last tip it compiles at and the first it fails at, by
    index, (-1, 0) where it fails at the first already. They are neighbours, unless a tip between them was not
    measured."""
    between: dict[str, tuple[int, int]] = {}
    first = compiled(root, tips[0], red, run)
    for f in red:
        between[f.unit_id()] = {True: (0, len(tips) - 1), False: (-1, 0), None: (-1, len(tips) - 1)}[first[f.unit_id()]]
    open_ = [f for f in red if first[f.unit_id()] is True]
    while open_:
        groups: dict[tuple[int, int], list[leg_forms.Form]] = {}
        for f in open_:
            low, high = between[f.unit_id()]
            if high - low > 1:
                groups.setdefault((low, high), []).append(f)
        open_ = []
        for (low, high), forms in groups.items():
            middle = (low + high) // 2
            for name, good in compiled(root, tips[middle], forms, run).items():
                if good is None:
                    continue
                between[name] = (middle, high) if good else (low, middle)
                open_ += [f for f in forms if f.unit_id() == name]
    return between


# -- the judgment -----------------------------------------------------------------------------------


def judge(root: Path, base: str, queue: list[Queued], doc: dict, now: float, clock: Callable[[], float],
          run=leg_forms.bx_run, early: Callable[[dict], None] = lambda _doc: None) -> dict:
    """The verdicts 'doc' with those of the open items it does not hold yet: 'now' is when, 'clock' times the
    merges. 'early' is given what is known each time a form fails, before the others ended and before whose it is is
    known (`failing`)."""
    items = {i: row for i, row in doc["items"].items()
             if any(q.id == i and q.commit == row.get("commit") for q in queue) or now - row.get("at", 0) < KEEP_SECS}
    # One judged before the queue numbered it is called by its number and its branch from here.
    for q in queue:
        if q.id in items and q.seq is not None:
            items[q.id] = {**items[q.id], "seq": q.seq, "name": q.name(), "branch": q.branch}
    out = {"v": 1, "base": base, "items": items, "before": doc.get("before", []), "main": dict(doc.get("main", {}))}
    stacked = stack(root, base, queue, items, clock)

    def say(item: Queued, state: str, why: str = "", forms: list[dict] | None = None) -> None:
        items[item.id] = {"seq": item.seq, "commit": item.commit, "name": item.name(), "branch": item.branch,
                          "state": state, "why": why, "forms": forms or [], "tip": stacked.tip, "at": int(now)}

    for item in queue:
        if item.id in stacked.out and items.get(item.id, {}).get("state") != RED:
            say(item, UNJUDGED, stacked.out[item.id])
    if not stacked.new:
        print(f"queue-forms: no open item to judge on {base[:12]}")
        return out
    name_tip(root, stacked)
    print(f"queue-forms: {len(stacked.new)} item(s) at the tip {stacked.tip[:12]}, from {stacked.start[:12]}")
    failing: dict[str, dict] = {}

    def fails(form: leg_forms.Form, error: str) -> None:
        failing[form.unit_id()] = {"unit": form.unit_id(), "command": form.command(), "error": error, "tip": stacked.tip,
                                   "new": [[s.item.id, s.item.branch] for s in stacked.new]}
        early({**out, "failing": failing})

    got = leg_forms.judged_span(root, f"{stacked.start}..{stacked.tip}", leg_forms.LAND_FIRST, run, fails)
    out["before"] = []
    if got.status == 2:
        for step in stacked.new:
            say(step.item, UNJUDGED, "its forms were not measured")
        return out
    if got.status == 0:
        for step in stacked.new:
            say(step.item, PASSED, f"{len(got.chosen)} form(s)")
        return out
    # What the landing generates of the change is not in this tree.
    with scratch_objects(root):
        changed = sorted(preflight._touched(root, base, stacked.tip, {}))
    stale = bool(preflight.to_generate(root, changed, stacked.tip))
    tips = [stacked.start, *(s.commit for s in stacked.new)]
    where = starts_failing(root, tips, [f for _, f, _ in got.broke], run)
    blamed: dict[int, list[dict]] = {}
    doubt: set[int] = set()
    for _, form, error in got.broke:
        low, high = where[form.unit_id()]
        told = {"unit": form.unit_id(), "command": form.command(), "error": error, "form": dataclasses.asdict(form)}
        if high == 0:
            out["before"].append({**told, "at": tips[0]})
            if tips[0] == base:
                out["main"].setdefault(form.unit_id(), {**told, "item": "", "branch": "", "since": int(now), "red_at": base})
        elif high - low == 1:
            blamed.setdefault(high - 1, []).append(told)
        else:
            doubt.update(range(max(low, 0), high))
    for n, step in enumerate(stacked.new):
        if n in blamed and stale:
            say(step.item, UNJUDGED, "a form fails, and out/** of the tip is written only at the landing", blamed[n])
        elif n in blamed:
            say(step.item, RED, "a form starts failing with it", blamed[n])
        elif n in doubt or got.unmeasured:
            say(step.item, UNJUDGED, "a form that fails, or one that was not measured, may be its own")
        else:
            say(step.item, PASSED, f"{len(got.chosen)} form(s)")
    return out


def main_reds(root: Path, doc: dict, main: str) -> dict:
    """The verdicts 'doc' with the red forms of each item 'main' holds kept as main's, once."""
    held = dict(doc.get("main", {}))
    items = dict(doc["items"])
    asked = {i: row for i, row in items.items() if row["state"] == RED and not row.get("landed")}
    here = preflight._commits_here(root, (row["commit"] for row in asked.values()))
    for i, row in asked.items():
        if row["commit"] not in here or not preflight._is_ancestor(root, row["commit"], main):
            continue
        items[i] = {**row, "landed": True}
        for told in row["forms"]:
            # A row of before the form was kept cannot be asked again, and would be red for good.
            if "form" in told:
                held.setdefault(told["unit"], {**told, "item": i, "branch": row.get("branch", ""), "since": row["at"],
                                               "red_at": "", "tip": row["tip"]})
    return {**doc, "items": items, "main": held}


def asked_again(root: Path, doc: dict, main: str, run=leg_forms.bx_run) -> dict:
    """The verdicts 'doc' with main's red forms compiled at 'main': one that compiles there, or whose package or
    features are gone, is red no more; one that was not measured stays. One seen red on main itself is asked only where what it
    reads moved since."""
    held = doc.get("main", {})
    changed = stale_reds(root, doc, main)
    asked = {name: form_of(told) for name, told in held.items()
             if told["red_at"] != main and (name in changed or not told["red_at"] or told.get("reads") is None)}
    if not asked:
        return doc
    got = compiled(root, main, list(asked.values()), run)
    print(f"queue-forms: main's {len(asked)} red form(s) asked again at {main[:12]}: "
          f"{sum(v is True for v in got.values())} compile(s)")
    return {**doc, "main": {name: {**told, "red_at": main} if got.get(name) is False else told
                            for name, told in held.items() if got.get(name) is not True}}


def form_lines(told: dict) -> list[str]:
    return [f"    command: {told['command']}", f"    first error: {told['error'] or 'none printed'}"]


def main_lines(doc: dict) -> list[str]:
    """What is said of each form main does not compile in: since when, by which item, how to see it."""
    out = []
    for name, told in sorted(doc.get("main", {}).items(), key=lambda t: (t[1]["since"], t[0])):
        by = f"since {told['branch'] or 'an item'} ({told['item']}) landed" if told["item"] else "by no item known"
        when = time.strftime("%m-%d %H:%M", time.localtime(told["since"]))
        out += [f"main does not compile in {name}, {by}, known since {when}", *form_lines(told)]
    return out


def failing_lines(told: dict) -> list[str]:
    """What is said of a form that failed at the queue's tip before whose it is is known."""
    new = ", ".join(f"{branch or 'an item'} ({i})" for i, branch in told["new"])
    return [f"the queue's tip {told['tip'][:12]} does not compile in {told['unit']}; new in it: {new}", *form_lines(told),
            "  which of them it starts failing at, or that it is main's, is said once the other forms ended"]


def red_lines(item: str, row: dict) -> list[str]:
    """What an item's owner is told of its red."""
    lines = [f"{row.get('branch') or 'an item'} ({item}) does not compile at the queue's tip {row['tip'][:12]}: {row['why']}"]
    for form in row["forms"]:
        lines += [f"  {form['unit']}", *form_lines(form)]
    if row.get("landed"):
        return lines + ["  the item landed before this was known, so main is red with it: submit the fix"]
    return lines + ["  the item is still in the queue and lands when its turn comes, and main is then red with it: take it "
                    "back (bx --land-cancel) and submit it with the fix, or submit the fix behind it",
                    "  to see it: git show refs/wz/queue-forms/tip, or merge main and the items ahead into the branch"]


# -- one at a time ----------------------------------------------------------------------------------


@contextlib.contextmanager
def turn(at: Path) -> Iterator[bool]:
    """Held while this process may judge; False where one runs and another already waits for its turn."""
    import fcntl  # noqa: PLC0415 -- not on Windows, where nothing submits

    with open(at / WAITING, "a", encoding="utf-8") as waiting, open(at / RUNNING, "a", encoding="utf-8") as running:
        try:
            fcntl.flock(waiting, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            yield False
            return
        fcntl.flock(running, fcntl.LOCK_EX)
        fcntl.flock(waiting, fcntl.LOCK_UN)
        yield True


def fetched_main(root: Path, ref: str) -> str:
    """Main as its remote holds it now, kept under `ref`."""
    git(root, "fetch", "-q", "--refmap=", "--no-tags", "--no-write-fetch-head", preflight.REMOTE,
        f"+refs/heads/{preflight.TARGET}:{ref}")
    return git(root, "rev-parse", ref).decode().strip()


def ask(root: Path, submodules: Callable[[Path], None] = preflight.submodules_of) -> int:
    """Wait for the turn, and have the queue judged by main's own copy of this file."""
    at = home(root)
    at.mkdir(exist_ok=True)
    os.environ.setdefault("BX_PRIORITY", BAND)
    with turn(at) as mine:
        if not mine:
            print("queue-forms: one judgment runs and one waits for it, which reads the queue then")
            return EXIT_OK
        for _ in range(TRIES):
            try:
                base = fetched_main(root, MAIN_REF)
                copy = preflight.own_copy(root, COPY, base, submodules)
            except (GitError, OSError) as err:
                print(f"queue-forms: the queue's tip was not judged: {err}", file=sys.stderr)
                return EXIT_USAGE
            code = subprocess.run([sys.executable, "-I", "-B", str(copy / "scripts/lib/queue_forms.py"), "--judge", base],
                                  cwd=copy, stdin=subprocess.DEVNULL, check=False).returncode
            if code != EXIT_MOVED:
                return code
        print(f"queue-forms: the queue's tip was not judged: main moved {TRIES} times under it", file=sys.stderr)
        return EXIT_USAGE


def judge_queue(root: Path, base: str) -> int:
    """The queue's open items on main at `base`, whose copy `root` is."""
    at = home(root)
    bx = preflight.find_bx()
    queue, why = preflight.read_queue(root, bx) if bx else (None, "no bx on PATH or at ~/.local/bin/bx")
    if queue is None:
        print(f"queue-forms: the queue was not read: {why}", file=sys.stderr)
        return EXIT_USAGE
    try:
        if fetched_main(root, MAIN_REF) != base:
            return EXIT_MOVED
        preflight.fetch_items(root, queue)
        # First, those main's landings moved: what is known of them is of no use to anyone until they are asked.
        doc = noted(root, read(at))
        keep(at, doc)
        if stale_reds(root, doc, base):
            doc = noted(root, asked_again(root, doc, base))
            keep(at, doc)
        doc = judge(root, base, queue, doc, time.time(), time.monotonic, early=lambda known: keep(at, known))
        try:
            # An item may have landed while its forms compiled.
            main = fetched_main(root, MAIN_REF)
        except GitError:
            keep(at, doc)
            raise
        doc = noted(root, main_reds(root, doc, main))
        keep(at, doc)
        # Last, so that no new item's verdict waits for it.
        keep(at, noted(root, asked_again(root, doc, main)))
    except (GitError, preflight.TookTooLong, subprocess.CalledProcessError) as err:
        print(f"queue-forms: the queue's tip was not judged: {err}", file=sys.stderr)
        return EXIT_USAGE
    return EXIT_OK


def start(root: Path) -> int:
    at = home(root)
    at.mkdir(exist_ok=True)
    why = started([str(Path(__file__).resolve()), "--ask"], root, at / LOG)
    if why:
        print(f"queue-forms: the compile of the queue's tip was started and {why}; its log is {at / LOG}", file=sys.stderr)
        return EXIT_USAGE
    print(f"queue-forms: the queue's tip is compiled apart from this call; its log is {at / LOG}")
    return EXIT_OK


def row_of(doc: dict, item: str) -> tuple[str, dict] | None:
    """The verdict of an item named by its id or its number."""
    return next(((i, row) for i, row in doc["items"].items() if item in (i, str(row["seq"]))), None)


def news(doc: dict, item: str, old: Container[str] = ()) -> dict[str, list[str]]:
    """What a wait for `item`, or for any where it is "", has to say, each by the name it is told once under. Who waits
    for any is another than who waits for one, so neither is told in the other's place. `old` are main's forms whose red says
    nothing of main as it is (`stale_reds`)."""
    if item:
        found = row_of(doc, item)
        rows = [found] if found is not None else []
        return {f"{i}-{row['commit'][:12]}": red_lines(i, row) for i, row in rows if row["state"] == RED}
    # A row of before the form was kept was red when nobody waited so, and is old.
    out = {f"any-{i}-{row['commit'][:12]}": red_lines(i, row) for i, row in doc["items"].items()
           if row["state"] == RED and any("form" in told for told in row["forms"])}
    for name, told in doc.get("failing", {}).items():
        out[f"any-{name.replace(':', '_')}-{told['tip'][:12]}"] = failing_lines(told)
    for name, told in doc.get("main", {}).items():
        if not told["item"] and name not in old:
            out[f"any-{name.replace(':', '_')}-{told['since']}"] = main_lines({"main": {name: told}})
    return out


def watch(root: Path, item: str, pause: Callable[[float], None] = time.sleep) -> int:
    at = home(root)
    while True:
        doc = read(at)
        old = {} if item or not doc.get("main") else stale_reds(root, doc, MAIN_REF)
        new = {name: lines for name, lines in news(doc, item, old).items() if not (at / TOLD / name).exists()}
        if new:
            for line in itertools.chain(*new.values()):
                print(f"queue-forms: {line}", file=sys.stderr)
            (at / TOLD).mkdir(exist_ok=True)
            for name in new:
                (at / TOLD / name).touch()
            return EXIT_RED
        pause(WATCH_SECS)


# -- the selftest -----------------------------------------------------------------------------------


#: A workspace of one engine, its use and its tests, whose three merges git makes and cargo does not take.
TREE = {
    "w/Cargo.toml": '[workspace]\nmembers = ["engine", "app"]\n',
    "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "app"\nversion = "0.1.0"\ndependencies = [\n "engine",\n]\n\n'
                     '[[package]]\nname = "engine"\nversion = "0.1.0"\n'),
    "w/engine/Cargo.toml": '[package]\nname = "engine"\nversion = "0.1.0"\n\n[dependencies]\n' + "".join(
        f'# {i}\n' for i in range(8)) + "\n[features]\nextra = []\n",
    "w/engine/src/lib.rs": "pub struct Engine;\n\nimpl Engine {\n    pub fn table(&self) {}\n\n    pub fn rows(&self) {}\n}\n",
    "w/engine/tests/step.rs": ("use engine::Engine;\n" + "".join(f"// {i}\n" for i in range(8))
                               + "\n#[test]\nfn steps() {\n    Engine.rows();\n}\n"),
    "w/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n\n[dependencies]\nengine = { path = "../engine" }\n',
    "w/app/src/lib.rs": "pub fn run() {\n    engine::Engine.rows();\n}\n",
    row_table.LEGS_TABLE: row_table.legs_text(["engine|hook|extra||"]),
}
IMPORT = "use std::sync::atomic::Ordering;\n"


def _broken(tree: GitTree, package: str) -> str:
    """The first error a compiler gives of a package of TREE's shape at 'tree', for the two mistakes the cases
    make: a call of a method that is not there, and an import given twice."""
    lib = tree.text("w/engine/src/lib.rs") or ""
    if package == "engine" and (tree.text("w/engine/tests/step.rs") or "").count(IMPORT) > 1:
        return "error[E0252]: the name 'Ordering' is defined multiple times"
    if package == "app" and ".table()" in (tree.text("w/app/src/lib.rs") or "") and "fn table" not in lib:
        return "error[E0599]: no method named 'table' found for struct 'Engine' in the current scope"
    return ""


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: object, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"queue_forms selftest: {name} FAILED {detail}")
        cases += 1

    asked: list[tuple[str, list[str]]] = []
    unstarted: set[str] = set()

    def fleet(root: Path, commit: str, units: list[dict], heard=lambda _row: None) -> leg_forms.Ran:
        """Compiles nothing: says of each unit what _broken does of its package at the commit."""
        tree = GitTree(root, commit)
        names = {u["name"]: u["argv"][u["argv"].index("-p") + 1] for u in units}
        asked.append((commit, sorted(names)))
        said = {n: _broken(tree, p) for n, p in names.items()}
        rows = {n: {"name": n, "exit": None if commit in unstarted else 1 if why else 0} for n, why in said.items()}
        status = 2 if commit in unstarted else 1 if any(said.values()) else 0
        for row in rows.values():
            heard(row)
        return leg_forms.Ran(status, rows, {f"host-{n.replace(':', '_')}.log": f"FAIL\n{w}\n" for n, w in said.items() if w})

    def queued(n: int, commit: str) -> Queued:
        return Queued(n, f"id{n}", commit, f"b{n}")

    with Fixture() as fx, tempfile.TemporaryDirectory() as scratch:
        root = fx.root
        for key, value in (("core.hooksPath", "/dev/null"), ("commit.gpgsign", "false"), ("gc.auto", "0")):
            git(root, "config", key, value)

        def on(base: str, files: dict[str, str]) -> str:
            git(root, "checkout", "-q", "--detach", base)
            return fx.commit(files)

        known: list[dict] = []

        def judged(queue: list[Queued], doc: dict | None = None, base: str = "") -> dict:
            asked.clear()
            known.clear()
            with open(Path(scratch) / "said", "a", encoding="utf-8") as said, contextlib.redirect_stdout(said), \
                    contextlib.redirect_stderr(said):
                return judge(root, base or main, queue, doc or {"items": {}}, 1000.0, lambda: 0.0, fleet,
                             lambda doc: known.append(json.loads(json.dumps(doc))))

        def states(doc: dict) -> dict[str, str]:
            return {i: row["state"] for i, row in doc["items"].items()}

        lib, step, app = (TREE[f"w/{p}"] for p in ("engine/src/lib.rs", "engine/tests/step.rs", "app/src/lib.rs"))
        main = fx.commit(TREE)
        # 2026-12-24: an item took a method away while another, written before it, added a call of it.
        gone = queued(1, on(main, {"w/engine/src/lib.rs": lib.replace("    pub fn table(&self) {}\n\n", "")}))
        calls = queued(2, on(main, {"w/app/src/lib.rs": app + "\npub fn first() {\n    engine::Engine.table();\n}\n"}))
        beside = queued(3, on(main, {"w/README.md": "words\n", "w/engine/src/more.rs": "// nothing\n"}))
        # Red if each alone is refused: the author's build is then enough and the tip adds nothing.
        expect("CONTROL: each of two items compiles alone",
               states(judged([gone])) == {"id1": PASSED} and states(judged([calls])) == {"id2": PASSED},
               (Path(scratch) / "said").read_text(encoding="utf-8"))
        both = judged([gone, calls, beside])
        # Red if the tip is not what is compiled, or the red is charged to the item it is not of.
        expect("a call of a method an item ahead takes away is red, and charged to the item that adds the call",
               states(both) == {"id1": PASSED, "id2": RED, "id3": PASSED}, both)
        # Red if a form that failed waits for the others to be said, or is charged before it is known whose it is.
        (unit, told), = known[0]["failing"].items()
        expect("a form that failed is said as it ends, with the items new at the tip and as no one's yet",
               len(known) == 1 and told["new"] == [["id1", "b1"], ["id2", "b2"], ["id3", "b3"]] and "id2" not in known[0]["items"]
               and list(news(known[0], "")) == [f"any-{unit.replace(':', '_')}-{told['tip'][:12]}"]
               and "b2 (id2)" in news(known[0], "").popitem()[1][0] and "failing" not in both, known)
        said = red_lines("id2", both["items"]["id2"])
        expect("its owner is told the form's command and the compiler's first error",
               any("command: bx -- cargo clippy" in ln and "-p app" in ln for ln in said)
               and any("no method named 'table'" in ln for ln in said) and any("still in the queue" in ln for ln in said)
               and said[0].startswith("b2 (id2) "), said)
        tip = git(root, "rev-parse", TIP_REF).decode().strip()
        expect("the tip is a commit of the clone that its ref names, and holds every item",
               all(preflight._is_ancestor(root, i.commit, tip) for i in (gone, calls, beside)) and asked[0][0] == tip)

        # The next reading asks for what was submitted since, over the items that passed.
        later = queued(4, on(main, {"w/app/src/lib.rs": "// first\n" + app}))
        after = judged([gone, calls, beside, later], both)
        expect("an item submitted later is judged alone, over those that passed and without the red one",
               states(after) == {"id1": PASSED, "id2": RED, "id3": PASSED, "id4": PASSED}
               and len(asked) == 1 and not preflight._is_ancestor(root, calls.commit, asked[0][0])
               and preflight._is_ancestor(root, gone.commit, asked[0][0]), (after, asked))
        # Red if a queue that did not change is compiled again.
        expect("with nothing new, nothing is asked", states(judged([gone, calls, beside, later], after)) == states(after)
               and asked == [])
        # One submitted before the queue numbered it, and red already: its owner waits for it by either name.
        unnumbered = judged([gone, Queued(None, "id2", calls.commit), Queued(None, "id3", beside.commit)])
        numbered = judged([gone, calls, beside], unnumbered)
        expect("a verdict made before the queue gave the item its number is that item's after, and is not asked again",
               states(unnumbered) == states(numbered) == {"id1": PASSED, "id2": RED, "id3": PASSED} and asked == []
               and unnumbered["items"]["id3"]["name"].startswith("item id3 (received")
               and row_of(unnumbered, "2") is None and (row_of(numbered, "2") or ("",))[0] == "id2"
               and [numbered["items"]["id2"][k] for k in ("name", "branch")] == [calls.name(), "b2"], (unnumbered, numbered))
        # Red if a new commit under an item's id keeps the old one's verdict.
        moved = queued(2, on(main, {"w/app/src/lib.rs": app + "\npub fn first() {}\n"}))
        expect("an item given another commit is judged again", states(judged([gone, moved], both))["id2"] == PASSED)

        # An import two items each add at a place of its own, in a test's file.
        early = queued(5, on(main, {"w/engine/tests/step.rs": IMPORT + step}))
        late = queued(6, on(main, {"w/engine/tests/step.rs": step.replace("\n#[test]", IMPORT + "\n#[test]")}))
        twice = judged([early, beside, late])
        expect("an import given twice by two items is red, and charged to the later",
               states(twice) == {"id5": PASSED, "id3": PASSED, "id6": RED}, twice)
        # Main moved: the import is main's now, and the item that waited is the one that breaks.
        landed = on(main, {"w/engine/tests/step.rs": IMPORT + step, "w/note": "x"})
        expect("what main gained counts as what is ahead", states(judged([late], base=landed)) == {"id6": RED})

        # A dependency each side adds beside its own neighbours: no form of the tree could start.
        manifest = TREE["w/engine/Cargo.toml"]
        dep = 'support = "1"\n'
        one = queued(7, on(main, {"w/engine/Cargo.toml": manifest.replace("# 0\n", "# 0\n" + dep)}))
        two = queued(8, on(main, {"w/engine/Cargo.toml": manifest.replace("# 7\n", "# 7\n" + dep)}))
        manifests = judged([one, two, beside])
        expect("an item whose merge leaves a manifest unread is left out, and what is behind it judged",
               states(manifests) == {"id7": PASSED, "id8": UNJUDGED, "id3": PASSED}
               and "conflicts" in manifests["items"]["id8"]["why"], manifests)

        # A main that does not compile is no item's red.
        broken = on(main, {"w/engine/src/lib.rs": lib.replace("table", "sheet"),
                           "w/app/src/lib.rs": app + "\npub fn first() {\n    engine::Engine.table();\n}\n"})
        edits = queued(9, on(broken, {"w/app/src/lib.rs": "// top\n" + app + "\npub fn first() {\n    engine::Engine.table();\n}\n"}))
        already = judged([edits], base=broken)
        expect("a form red without the new items is charged to none of them, and said",
               states(already) == {"id9": PASSED} and [f["at"] for f in already["before"]] == [broken], already)
        name = already["before"][0]["unit"]
        expect("and is kept as main's, of no item", already["main"].keys() == {name} and not already["main"][name]["item"]
               and "by no item known" in main_lines(already)[0], already["main"])
        # Red where a red that landed before its verdict is nobody's to hear, or is main's for good.
        expect("an item that did not land gives main no red", main_reds(root, both, main)["main"] == {})
        with_it = git(root, "commit-tree", f"{calls.commit}^{{tree}}", "-p", gone.commit, "-p", calls.commit, "-m", "landed",
                      env={**os.environ, **FIXTURE_COMMIT_ENV}).decode().strip()
        taken = main_reds(root, both, with_it)
        (unit, held), = taken["main"].items()
        expect("the red forms of an item that landed are main's, by that item",
               (held["item"], held["branch"]) == ("id2", "b2") and "since b2 (id2) landed" in main_lines(taken)[0]
               and "no method named 'table'" in main_lines(taken)[2]
               and "landed before this was known" in red_lines("id2", taken["items"]["id2"])[-1], taken)
        old = {**both, "items": {"id2": {**both["items"]["id2"], "forms": [{"unit": "u", "command": "c", "error": ""}]}}}
        expect("a row that kept no form to ask again gives main none", main_reds(root, old, with_it)["main"] == {})

        def again_at(commit: str, doc: dict) -> dict:
            asked.clear()
            with open(os.devnull, "w", encoding="utf-8") as none, contextlib.redirect_stdout(none):
                return asked_again(root, json.loads(json.dumps(doc)), commit, fleet)

        # With what a form's reads are read by (`reads_of`).
        red_still = on(gone.commit, {"w/app/src/lib.rs": app + "\npub fn first() {\n    engine::Engine.table();\n}\n", "scripts/run-ci.sh": "",
                                     ".github/workflows/ci.yml": "jobs: {}\n", "scripts/lib/shape_runner.py": "", "rust-toolchain.toml": ""})
        still = again_at(red_still, taken)
        expect("a form main still does not compile in stays main's", still["main"].keys() == {unit}
               and asked == [(red_still, [unit])] and still["main"][unit]["red_at"] == red_still, (still, asked))
        expect("and is not asked twice at one commit", again_at(red_still, still)["main"] == still["main"] and asked == [])
        unstarted.add(gone.commit)
        expect("nor taken for mended where no machine compiled it", again_at(gone.commit, still)["main"].keys() == {unit})
        unstarted.clear()
        mended = again_at(gone.commit, still)
        expect("one that compiles again is main's no more, and does not come back by the item it came in by",
               mended["main"] == {} and main_reds(root, mended, with_it)["main"] == {}, mended)
        # A red is of the files its form read. Red if one is asked again where none of them moved, or stands where one did.
        seen = noted(root, still)
        expect("a red of main is kept with the commit it was seen at and what its form reads there",
               seen["main"][unit]["seen"] == red_still and "w/app/**" in seen["main"][unit]["reads"]
               and "**" not in seen["main"][unit]["reads"]
               and noted(root, seen) == seen, seen["main"][unit])
        beside_it = on(red_still, {"docs/note.md": "x\n"})
        expect("it stands where no file it reads moved, and is not asked again", stale_reds(root, seen, beside_it) == {}
               and again_at(beside_it, seen)["main"] == seen["main"] and asked == [], asked)
        mending = on(red_still, {"w/app/src/lib.rs": app})
        expect("where one moved it says nothing of main, and is asked again", stale_reds(root, seen, mending).keys() == {unit}
               and red_still[:12] in stale_reds(root, seen, mending)[unit] and again_at(mending, seen)["main"] == {}
               and asked == [(mending, [unit])], (stale_reds(root, seen, mending), asked))
        expect("and nobody is told of it as main's", "any-u-1" in news({"items": {}, "main": {"u": {**seen["main"][unit], "item": "", "since": 1}}}, "")
               and news({"items": {}, "main": {"u": {**seen["main"][unit], "item": "", "since": 1}}}, "", {"u"}) == {})
        landed_red = noted(root, taken)["main"][unit]
        expect("one that came with an item is of the tip it was judged at", landed_red["seen"] == taken["items"]["id2"]["tip"], landed_red)
        # Red if a run that measured nothing is a pass, or a red.
        asked.clear()
        stacked_tip = stack(root, main, [gone, calls], {}, lambda: 0.0).tip
        unstarted.add(stacked_tip)
        expect("a tip no machine compiled leaves its items unjudged, to be asked again",
               states(judged([gone, calls])) == {"id1": UNJUDGED, "id2": UNJUDGED})
        unstarted.clear()
        # A form of a feature the later item adds, asked at a tip that has none of it.
        form = leg_forms.Form("w", "", "engine", ("fresh",))
        fresh = on(main, {"w/engine/Cargo.toml": manifest + "fresh = []\n"})
        asked.clear()
        expect("a form whose feature is not there yet has nothing to fail, and is not compiled",
               compiled(root, main, [form], fleet) == {form.unit_id(): True} and asked == []
               and compiled(root, fresh, [form], fleet) == {form.unit_id(): True} and len(asked) == 1, asked)
        # Red if a commit whose program cannot check the shipped library is charged with it.
        ships = leg_forms.Form("w", "", "engine", (), run=("python3", leg_forms.SHIPPED_PROGRAM, "--type-check-shipped", "p"))
        expect("so has a build of the shipped library at a commit whose program does not make it",
               compiled(root, fresh, [ships], fleet) == {ships.unit_id(): True} and len(asked) == 1, asked)

        # The clone's file, who is told of it, and whose turn it is.
        at = home(root)
        at.mkdir()
        expect("no verdicts yet read as none", read(at)["items"] == {})
        keep(at, both)
        expect("what is kept is read back", read(at) == json.loads(json.dumps(both)))
        rounds = 0

        def give_up(_secs: float) -> None:
            nonlocal rounds
            rounds += 1
            raise TimeoutError

        with open(os.devnull, "w", encoding="utf-8") as none, contextlib.redirect_stderr(none):
            first = watch(root, "2", give_up)
            for item in ("id2", "id1", "77"):
                with contextlib.suppress(TimeoutError):
                    watch(root, item, give_up)
        # Red if a red is told at every wait, which could then never see the item's end, or another item is told.
        expect("a red is told once, by the item's id or number, and what is not red is waited on",
               first == EXIT_RED and rounds == 3, (first, rounds))
        # Red if who hands reds on is told nothing of one that landed, or one wait's word is the other's.
        (at / preflight.MAIN_RED[1]).unlink()
        keep(at, {**taken, "items": {**taken["items"], "old": {**old["items"]["id2"], "at": 1}},
                  "main": {**taken["main"], name: already["main"][name]}})
        expect("what is known of main's red is left where the preflight reads it",
               preflight.main_red(root, main) == (main_lines(read(at)), []) != ([], []))
        with io.StringIO() as heard, contextlib.redirect_stderr(heard):
            any_red = watch(root, "", give_up)
            words = heard.getvalue()
            before_again = rounds
            with contextlib.suppress(TimeoutError):
                watch(root, "", give_up)
        expect("a wait for any item is told once of one that landed and of a red of no item, and of no old row",
               any_red == EXIT_RED and rounds == before_again + 1 and "b2 (id2) does not compile" in words
               and "by no item known" in words and "(old)" not in words, (any_red, rounds, words))
        with turn(at) as mine:
            import fcntl  # noqa: PLC0415

            with open(at / WAITING, "a", encoding="utf-8") as waiting:
                fcntl.flock(waiting, fcntl.LOCK_EX)
                with turn(at) as third:
                    expect("one runs, one waits and a third has nothing to add", mine and not third)
        with turn(at) as again:
            expect("a turn that ended is free", again)

        # Whose code judges: main's, whose own program says here what it was asked, while the caller's tree has another.
        says = ("import pathlib, sys\nat = pathlib.Path.cwd()\nsaid = at.parents[2] / '.git/said'\n"
                "print(*sys.argv[1:], pathlib.Path(__file__).resolve() == at / 'scripts/lib/queue_forms.py', file=open(said, 'a'))\n"
                "sys.exit(STATUS)\n")
        git(root, "remote", "add", preflight.REMOTE, str(root))
        laid: list[Path] = []

        def asked_at(status: str) -> tuple[str, int, list[str]]:
            tip = on(main, {"scripts/lib/queue_forms.py": says.replace("STATUS", status)})
            git(root, "branch", "-f", preflight.TARGET, tip)
            git(root, "checkout", "-q", "--detach", main)
            (root / ".git/said").unlink(missing_ok=True)
            with open(os.devnull, "w", encoding="utf-8") as none, contextlib.redirect_stderr(none):
                code = ask(root, laid.append)
            return tip, code, (root / ".git/said").read_text(encoding="utf-8").splitlines()

        tip, code, words = asked_at("0")
        # Red if the tree of a submission, which moves on, judges the queue.
        expect("the queue is judged by main's program, in the judge's own copy of it",
               (code, words) == (EXIT_OK, [f"--judge {tip} True"]) and laid == [root.joinpath(*preflight.COPIES, COPY)]
               and git(root, "rev-parse", "HEAD").decode().strip() == main, (code, words, laid))
        tip, code, words = asked_at(f"{EXIT_MOVED} if said.read_text().count('judge') < 3 else 0")
        expect("a main that moved under a judging is asked again", (code, words) == (EXIT_OK, [f"--judge {tip} True"] * 3), (code, words))
        tip, code, words = asked_at(str(EXIT_MOVED))
        expect("and not without end", (code, len(words)) == (EXIT_USAGE, TRIES), (code, words))
        expect("how a judging ended is said", asked_at(str(EXIT_USAGE))[1] == EXIT_USAGE)
        # Red if a copy left with a file changed, or by a move that was ended, is judged by or ends every judging after it.
        copy = root.joinpath(*preflight.COPIES, COPY)
        (copy / "scripts/lib/queue_forms.py").write_text("raise SystemExit(9)\n", encoding="utf-8")
        tip, code, words = asked_at("0")
        expect("a copy moves to main whatever it was left with", (code, words) == (EXIT_OK, [f"--judge {tip} True"]), (code, words))
        (Path(git(copy, "rev-parse", "--absolute-git-dir").decode().strip()) / "index.lock").write_text("", encoding="utf-8")
        tip, code, words = asked_at("0")
        expect("one git cannot move is made again", (code, words) == (EXIT_OK, [f"--judge {tip} True"]), (code, words))
        shutil.rmtree(copy)
        tip, code, words = asked_at("0")
        expect("and so is one that is gone", (code, words) == (EXIT_OK, [f"--judge {tip} True"])
               and "locked" in git(root, "worktree", "list", "--porcelain").decode(), (code, words))

        # Who starts a judgment hears that it is loaded, or that it ended before it was.
        slow = Path(scratch) / "slow.py"
        slow.write_text(f"import sys\nsys.path.insert(0, {str(Path(__file__).resolve().parent)!r})\nimport apart\n"
                        "if 'broken' in sys.argv:\n    sys.exit(3)\n"
                        "if 'killed' in sys.argv:\n    import os\n    os.kill(os.getpid(), 9)\nif 'deaf' not in sys.argv:\n    apart.loaded()\n"
                        "sys.stdin.read()\n", encoding="utf-8")
        log = Path(scratch) / "log"
        # Red if the caller goes on, and moves its tree, before the program has read what it runs.
        expect("a program that loaded is said so", started([str(slow)], root, log) == "")
        expect("one that ended before it is said with its status", "ended 3" in started([str(slow), "broken"], root, log))
        expect("and so is one that never says it", "ended 0" in started([str(slow), "deaf"], root, log))
        # Red if a program killed as it loads leaves its caller waiting for its word.
        expect("one that was killed before it is said with the signal", "ended -9" in started([str(slow), "killed"], root, log))
    print(f"queue_forms selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    what = parser.add_mutually_exclusive_group(required=True)
    for flag in ("--start", "--ask", "--selftest"):
        what.add_argument(flag, action="store_true")
    what.add_argument("--watch", metavar="ITEM", nargs="?", const="")
    what.add_argument("--judge", metavar="COMMIT")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.start:
        return start(ROOT)
    if args.ask:
        return ask(ROOT)
    if args.judge:
        return judge_queue(ROOT, args.judge)
    return watch(ROOT, args.watch)


if __name__ == "__main__":
    tool_memory.hold(__file__)
    loaded()
    sys.exit(main(sys.argv[1:]))
