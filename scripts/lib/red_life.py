#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the life of each unit red on main, from the run that saw it red
to the run that saw it go, read from the hosted runs, the rows of `deploy/red-lanes.json` and the
`Repays:` trailers of main's history (docs/design/red-lifecycle.md).

    red_life.py [--repo OWNER/NAME] [--days N] [--json]
    red_life.py --sheriff [--apply | --land] [--repo OWNER/NAME] [--days N]
    red_life.py --confirm [--apply] [--repo OWNER/NAME] [--days N]
    red_life.py --forms [--apply | --land]
    red_life.py --own UNIT --owner NAME
    red_life.py --selftest

## What is read

- **Observations.** Every finished run of the hosted workflows (`lane_verdicts.WORKFLOWS`) on main
  of the last `--days` days (`DAYS` by default): its jobs, its plan, and the workflow file it ran,
  each read as `commit_verdict.observe` reads it at the commit it judged. A lane step's verdict is
  its lane's (`<lane>`), a job unit's is `job:<job id>` (`red_lanes.JOB`). The fingerprint of an
  observation is the digest the run's plan gave the unit (a reused pass has its source's).
- **Parts.** A hosted job runs a lane parted by its legs (`runci_plan.LEG_PARTED`) whole, and the
  fleet judges it by part (`<lane>:<part>`). Its step is read as a verdict of each part: a pass
  of every part when green, and when red, from the legs its job's log names as failed
  (`runci_plan.failed_legs`), a fail of their parts and a pass of the rest (`by_parts`). A part
  that turns red under a lane already red so opens a row of its own. A red step whose failed legs
  the log does not name whole stays the lane's.
- **Main's order.** The first-parent commits of `HEAD`, oldest first. A run that judged a commit
  off that line says nothing here.
- **Claims.** Each commit of main whose trailer says `Repays: <unit>` (`red_lanes.repays_of`), placed
  at the first-parent commit that landed it.
- **Rows.** `deploy/red-lanes.json` of the tree, and its history on main's first parents for the
  recurrences.

## The states (`life`, red-lifecycle.md 4)

At each commit the observations of a unit fold as one verdict: a fail when any run failed it there,
so a pass after a fail at one commit is a fail (red-lifecycle.md 8). From the row's `tip` on:

    claimed    a claim landed at L and no run judged the unit at L or later
    verified   the first verdict at L or later passed, at a fingerprint none of its fails had
    still red  the first verdict at L or later failed
    flaky      a pass at a fingerprint it failed at (a retry), or a pass and a fail at one commit,
               and nothing since passed at new inputs
    cleared    no claim, and a pass at a fingerprint none of its fails had
    open       none of these

A pass whose fingerprint was not read (a run with no plan kept) closes nothing and is said so.

## The sheriff (red-lifecycle.md 5)

`--sheriff` is what the red sheriff runs, a timer on a machine that reads GitHub and holds a clone
(`deploy/red-sheriff/`), as an author of its own: its change lands as an item through
`scripts/land.sh` like any other (`--land`), so no derivation of the landing queue reads the
network. It opens a row (`source: hosted`) for each unit whose newest verdict is a fail and that has no row, with
the first commit of the red streak as its `tip`, its newest failing fingerprint as its `digest` and
the run, job, hosted unit and first failing line as its `evidence` (the failed job's first error
annotation, red-lifecycle.md 3). It removes the row of a hosted red that is `verified` or `cleared`.
A row it did not write (the fleet's postsubmit tier's) it never touches; a row's owner it keeps; a
unit `deploy/quarantine.json` holds gets no row. With `--apply` it writes the file; without, it
prints what it would write. With `--land` it commits the file alone on a branch named for the commit
it read at and submits it to the landing queue (`land_change`), when the file changed; a reading
that changes nothing lands nothing. What it writes is a function of the tree, the runs and the day:
the rows sorted by unit, each read from the runs as they are, so two readings of the same runs on
one day land one file. When the runs cannot be read, it changes no row and writes the reason
in the file's `sheriff` note (`red_lanes.with_sheriff`), and it exits 0: a reading that failed is
no verdict and holds no landing.

## No verdict is red

A lane step that a run cut while it ran (`cancelled`) judged nothing, and a lane that measures or
compares and ends with nothing measured is no pass either: run-ci.sh fails a lane that ran nothing
where the run arms `WZ_DECLINED_EXPECT`, as every hosted workflow does, and a measuring lane's
NOT-MEASURED ends its leg in a failure (Layers Irg, Irs and Ird). So the reading takes a cut step as a
fail (`unjudged`), and the sheriff opens its row as it opens a red's. A cut step's fingerprint is
no input it failed at: a later pass at the same inputs is the first verdict there, and clears it.

## Owners

A row the sheriff opens takes its owner from the file's owners table by its unit's area
(`red_lanes.owner_for`), so each red of a night has an owner the morning after it, written by the
same reading that writes the row; `--own` names another for one row.

## Forms red after their landing (`--forms`)

The landing queue compiles the first `leg_forms.LAND_FIRST` forms of a candidate before it lands
(pre-push gate 1l), and a candidate is a batch: `--forms` reads each landing of it alone, so it
asks for every form of each and leaves none to a cut of its own, for a form past the batch's cut may
stand first in its landing's. For each landing on main's first parents since the last reading (a mark
in the clone's git directory, machine-local), the forms of that landing's change, together, at main's
tip, in one `bx --checks land-forms` call, which answers one compiled over the same files from the
verdict it kept, and again the form of each open row it wrote. A form that does not compile opens a row
(`source: land`) owned by the first landing that asked for it, with that item's Change-Id as the culprit and the form's command
and first error as its note; a row whose form compiles at the tip goes. With `--land` the file
lands as the sheriff's rows do. deploy/red-sheriff/run.sh runs it before each reading.

## The confirmation run (red-lifecycle.md 9)

`--confirm` asks for the run that judges a `claimed` unit when only a night does: for each night
title owing such a unit, one ask (`night_dispatch.ask`) at the newest landing that claims one
(`confirmation`). A unit a push run or a change run judges is asked nothing; a night asked within
`night_dispatch.PERIOD_H` hours, or in flight, at the landing or later is not asked again. It reads
only the runs since the oldest repay that landed. Without `--apply` it says what it would ask.
`night-dispatch.yml` runs it after each dispatch.

## Exit codes

0 answered (a red is data); 3 answered with some runs unread; 4 the runs could not be read; 2 usage
or a file that does not read. `--sheriff` exits 0 unless its file does not read (2); with `--land`,
its item's end as `scripts/land.sh --wait` gives it (0 landed or nothing to land, 1 returned), or
the submission's exit when the queue took nothing.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import red_lanes  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-red-life/1"
#: The days of hosted runs read by default.
DAYS = 14
#: A row opened again within this many days of its unit's last row closing is a recurrence.
RECUR_DAYS = 14
#: The one file the sheriff writes: a file items write too, merged by its rows (`red_lanes.py --merge`).
WRITES = red_lanes.RED_LANES
#: The branch a reading's change is committed on, before the commit it is read at (`land_change`):
#: deploy/red-sheriff/run.sh deletes those that landed.
SHERIFF_BRANCH = "red-sheriff"
#: The longest first failing line kept in a row.
LINE_MAX = 200

PASS, FAIL = "pass", "fail"
OPEN, CLAIMED, VERIFIED, STILL_RED, FLAKY, CLEARED = "open", "claimed", "verified", "still red", "flaky", "cleared"
#: The states whose row the sheriff removes.
CLOSED = (VERIFIED, CLEARED)
EXIT_OK, EXIT_USAGE, EXIT_PARTIAL, EXIT_UNREAD = 0, 2, 3, 4

DIGEST = re.compile(r"^[0-9a-f]{64}$")


class Seen(NamedTuple):
    """One run's verdict of a unit at the commit it judged."""
    unit: str
    commit: str
    verdict: str
    digest: str | None
    run: int
    attempt: int
    job: str
    hosted: str
    when: str
    #: the API's id of the job (its check run), for its annotations; None for a reused pass
    job_id: int | None = None
    #: of a part of a lane parted by its legs (`by_parts`), the legs of it that failed
    legs: tuple[str, ...] = ()
    #: a fail that is no verdict: the step was cut while it ran (`No verdict is red`)
    unjudged: bool = False


class Life(NamedTuple):
    state: str
    why: str
    #: the landing that claims the repay, or ""
    claim: str = ""
    #: the commit whose verdict decided the state, or ""
    at: str = ""
    run: int | None = None


# -- the derivation --------------------------------------------------------------------------------


def unit_name(lane: str, job_id: str) -> str:
    """A hosted unit's row unit: its lane, or `job:<job id>` for a job that runs no lane step."""
    return lane if lane else f"{red_lanes.JOB}:{job_id}"


def by_commit(seen: Iterable[Seen], order: list[str]) -> list[tuple[str, list[Seen]]]:
    """The observations on main's first parents, grouped by commit, oldest commit first."""
    pos = {c: i for i, c in enumerate(order)}
    groups: dict[str, list[Seen]] = {}
    for s in seen:
        if s.commit in pos:
            groups.setdefault(s.commit, []).append(s)
    return sorted(groups.items(), key=lambda kv: pos[kv[0]])


def verdict_at(group: list[Seen]) -> str:
    """The verdict of a unit at one commit: a fail when any run failed it there."""
    return FAIL if any(s.verdict == FAIL for s in group) else PASS


def life(row: dict, order: list[str], seen: list[Seen], claims: list[str]) -> Life:
    """The state of a row (module docstring): `seen` its unit's observations, `claims` the landings
    whose commits say they repay it."""
    pos = {c: i for i, c in enumerate(order)}
    tip = pos.get(str(row.get("tip")), -1)
    groups = [(c, g) for c, g in by_commit(seen, order) if pos[c] >= tip]
    judged = {s.digest for _, g in groups for s in g if s.verdict == FAIL and s.digest and not s.unjudged}
    cut = {s.digest for s in seen if s.unjudged and s.digest}
    row_digest = str(row.get("digest"))
    failed = judged | ({row_digest} if row_digest in judged or row_digest not in cut else set())
    landed = [c for c in claims if c in pos and pos[c] > tip]
    claim = max(landed, key=lambda c: pos[c]) if landed else ""

    def newest_fail(g: list[Seen]) -> Seen:
        return max((s for s in g if s.verdict == FAIL), key=lambda s: (s.when, s.run))

    if claim:
        after = [(c, g) for c, g in groups if pos[c] >= pos[claim]]
        if not after:
            return Life(CLAIMED, "the repay landed and no run has judged the unit since", claim)
        c, g = after[0]
        if verdict_at(g) == FAIL:
            both = any(s.verdict == PASS for s in g)
            return Life(STILL_RED, "the first run after the repay failed it" + (" (and another passed it: flaky)"
                                                                               if both else ""),
                        claim, c, newest_fail(g).run)
        digests = {s.digest for s in g}
        if None in digests:
            return Life(CLAIMED, "the first run after the repay passed it, and its fingerprint was not read",
                        claim, c, g[0].run)
        if digests & failed:
            return Life(FLAKY, "the first run after the repay passed it at inputs it failed at: a retry, not a "
                        "repair", claim, c, g[0].run)
        return Life(VERIFIED, "the first run after the repay passed it at new inputs", claim, c, g[0].run)
    flaky: Life | None = None
    for c, g in groups:
        if pos[c] == tip and verdict_at(g) == FAIL and not any(s.verdict == PASS for s in g):
            continue
        if verdict_at(g) == FAIL:
            if any(s.verdict == PASS for s in g):
                flaky = Life(FLAKY, "a run passed it and another failed it at one commit", "", c, newest_fail(g).run)
            continue
        digests = {s.digest for s in g}
        if None in digests:
            continue
        if digests & failed:
            flaky = Life(FLAKY, "a run passed it at inputs it failed at: a retry, not a repair", "", c, g[0].run)
            continue
        return Life(CLEARED, "a run passed it at new inputs, and no commit says it repays it", "", c, g[0].run)
    return flaky or Life(OPEN, "no repay has landed, and no run has passed it since")


def red_streak(groups: list[tuple[str, list[Seen]]]) -> tuple[str, list[Seen]] | None:
    """The first commit of the red at the newest commit a run judged the unit, and that commit's
    observations; None when the newest verdict passed."""
    if not groups or verdict_at(groups[-1][1]) != FAIL:
        return None
    first = groups[-1]
    for c, g in reversed(groups):
        if verdict_at(g) != FAIL:
            break
        first = (c, g)
    return first


def recurred(history: list[tuple[str, list[str]]], days: int = RECUR_DAYS) -> set[str]:
    """The units of the newest rows that were opened again within `days` of their last row closing:
    `history` is the file's units at each commit that changed it, oldest first, as (day, units)."""
    closed: dict[str, dt.date] = {}
    again: set[str] = set()
    present: set[str] = set()
    for day, units in history:
        when = dt.date.fromisoformat(day)
        now = set(units)
        for unit in present - now:
            closed[unit] = when
            again.discard(unit)
        for unit in now - present:
            if unit in closed and (when - closed[unit]).days <= days:
                again.add(unit)
        present = now
    return again & present


class Sheriffed(NamedTuple):
    text: str
    opened: list[dict]
    closed: list[tuple[str, Life]]
    skipped: list[str]


def sheriff(text: str | None, order: list[str], seen: dict[str, list[Seen]], claims: dict[str, list[str]],
            today: dt.date, quarantined: Callable[[str, str], bool], lane_ids: set[str],
            job_ids: dict[str, list[str]] | None, evidence_of: Callable[[Seen], dict]) -> Sheriffed:
    """The file after the sheriff's reading (module docstring); ValueError when `text` does not read."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    out = red_lanes.with_sheriff(text, None, today.isoformat())
    owners = red_lanes.owners_of(text)
    closed: list[tuple[str, Life]] = []
    for row in rows:
        unit = str(row.get("lane"))
        if row.get("source") != "hosted":
            continue
        got = life(row, order, seen.get(unit, []), claims.get(unit, []))
        if got.state in CLOSED:
            out = red_lanes.opened(out, unit)
            closed.append((unit, got))
    opened: list[dict] = []
    skipped: list[str] = []
    for unit in sorted(seen):
        if red_lanes.row_of(rows, unit) is not None:
            continue
        streak = red_streak(by_commit(seen[unit], order))
        if streak is None:
            continue
        tip, group = streak
        newest = by_commit(seen[unit], order)[-1][1]
        fail = max((s for s in newest if s.verdict == FAIL), key=lambda s: (s.when, s.run))
        digest = next((s.digest for s in sorted(newest, key=lambda s: (s.when, s.run), reverse=True)
                       if s.verdict == FAIL and s.digest and DIGEST.match(s.digest)), None)
        if digest is None:
            skipped.append(f"{unit}: red at {fail.commit[:12]} (run {fail.run}), and no fingerprint of it was read")
            continue
        if quarantined(unit, digest):
            skipped.append(f"{unit}: red at {fail.commit[:12]}, held by deploy/quarantine.json")
            continue
        first = min((s for s in group if s.verdict == FAIL), key=lambda s: (s.when, s.run))
        evidence: dict = {"run": first.run, "job": first.job, "unit": first.hosted}
        more = evidence_of(first)
        if more.get("line"):
            evidence["line"] = str(more["line"])[:LINE_MAX]
        elif first.unjudged:
            evidence["line"] = "no verdict: the step was cancelled while it ran"
        if more.get("tests"):
            evidence["tests"] = list(more["tests"])[:red_lanes.TESTS_MAX]
        if first.legs:
            evidence["legs"] = list(first.legs)[:red_lanes.LEGS_MAX]
        row = {"lane": unit, "digest": digest, "tip": tip, "culprit": None,
               "since": (first.when[:10] if re.match(r"^\d{4}-\d{2}-\d{2}", first.when) else today.isoformat()),
               "source": "hosted", "evidence": evidence}
        owner = red_lanes.owner_for(owners, unit)
        if owner:
            row["owner"] = owner
        bad = red_lanes.check_row(0, row, lane_ids, job_ids)
        if bad:
            skipped.append(f"{unit}: its row would not hold: {'; '.join(bad)}")
            continue
        out = red_lanes.closed(out, row)
        opened.append(row)
    return Sheriffed(out, opened, closed, skipped)


def summary(states: list[tuple[dict, Life]], again: set[str]) -> dict:
    """The counts the coordinator reads (red-lifecycle.md 4)."""
    count = {s: 0 for s in (OPEN, CLAIMED, VERIFIED, STILL_RED, FLAKY, CLEARED)}
    for _, got in states:
        count[got.state] += 1
    unowned = sum(1 for row, got in states if got.state == OPEN and not row.get("owner"))
    return {"open": count[OPEN], "unowned": unowned, "claimed": count[CLAIMED], "still_red": count[STILL_RED],
            "flaky": count[FLAKY], "verified": count[VERIFIED], "cleared": count[CLEARED],
            "recurred": len({str(r.get("lane")) for r, _ in states} & again)}


def summary_line(s: dict) -> str:
    return (f"open {s['open']} (unowned {s['unowned']}), claimed {s['claimed']}, still red after a repay "
            f"{s['still_red']}, flaky {s['flaky']}, recurred {s['recurred']}; to close: verified {s['verified']}, "
            f"cleared {s['cleared']}")


def row_line(row: dict, got: Life) -> str:
    seen = row.get("evidence") or {}
    parts = [f"{row.get('lane')}@{str(row.get('tip'))[:12]}", got.state, f"owner {row.get('owner') or '-'}"]
    if seen:
        parts.append(f"run {seen.get('run')} / {seen.get('job')}" + (f' "{seen["line"]}"' if seen.get("line") else ""))
    if seen.get("tests"):
        parts.append(f"failed: {', '.join(seen['tests'][:3])}" + (f" and {len(seen['tests']) - 3} more"
                                                                  if len(seen["tests"]) > 3 else ""))
    if got.claim:
        parts.append(f"repay landed at {got.claim[:12]}")
    parts.append(got.why)
    return "  ".join(parts)


def owned(text: str | None, unit: str, owner: str) -> str:
    """The file with `owner` as the owner of `unit` 's row; ValueError when it has none."""
    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    row = red_lanes.row_of(rows, unit)
    if row is None:
        raise ValueError(f"{unit} has no row in {red_lanes.RED_LANES}")
    return red_lanes.closed(text, {**row, "owner": owner})


# -- the confirmation run (red-lifecycle.md 9) ------------------------------------------------------


def kinds_by_unit(owed: Iterable) -> dict[str, tuple[str, ...]]:
    """The kinds of run that owe each unit (`commit_verdict.Owed` rows): a lane by its lane steps, a
    job unit (`job:<job id>`) by its job."""
    out: dict[str, list[str]] = {}
    for o in owed:
        unit = o.lane if o.lane else f"{red_lanes.JOB}:{o.job_id}"
        out.setdefault(unit, [])
        out[unit] += [k for k in o.kinds if k not in out[unit]]
    return {unit: tuple(kinds) for unit, kinds in out.items()}


def owing(unit: str, kinds: dict[str, tuple[str, ...]]) -> tuple[str, ...]:
    """The kinds of run that owe a row's unit: a part's and a test case's are their lane's."""
    if unit in kinds:
        return kinds[unit]
    head = unit.split(red_lanes.test_legs.SEP, 1)[0]
    return kinds.get(head, kinds.get(red_lanes.lane_of(unit), ()))


class Confirm(NamedTuple):
    #: the landing to ask the runs of, or None when nothing is asked
    sha: str | None
    #: the runs asked for, in the table's order
    titles: list[str]
    #: why each claimed unit is or is not asked for
    lines: list[str]


def confirmation(claimed: list[tuple[str, str]], kinds: dict[str, tuple[str, ...]], nights: list[str],
                 changes: set[str], push: str, order: list[str], covered: list[tuple[str, str]]) -> Confirm:
    """What to ask so the next run that can judge each claimed unit runs it at its repay
    (red-lifecycle.md 9): `claimed` the units and the landings that claim them, `kinds` the kinds
    of run owing each unit, `nights` the titles a commit can be asked for in the table's order (no
    change run: the dispatcher owes one at the head on its own), `covered` the (title, commit) of
    each run asked or in flight. A unit a push run or a change run judges is asked nothing; a unit
    only nights judge asks its first night, unless one is asked or in flight at the landing or
    later. One ask names every title, at the newest landing that wants one: it holds every earlier
    landing of main's first parents."""
    pos = {c: i for i, c in enumerate(order)}
    lines: list[str] = []
    wanted: dict[str, int] = {}
    for unit, landing in claimed:
        by = owing(unit, kinds)
        at = pos.get(landing, -1)
        if not by:
            lines.append(f"{unit}: no run owes it, so no run can confirm its repay")
        elif push in by:
            lines.append(f"{unit}: the next push run judges it")
        elif any(k in changes for k in by):
            lines.append(f"{unit}: the change run the dispatcher owes the head judges it")
        else:
            title = next((t for t in nights if t in by), None)
            if title is None:
                lines.append(f"{unit}: only runs a commit cannot be asked for owe it ({', '.join(by)})")
            elif any(t == title and pos.get(s, -1) >= at for t, s in covered):
                lines.append(f"{unit}: '{title}' is asked or in flight at its repay or later")
            else:
                wanted[title] = max(wanted.get(title, -1), at)
                lines.append(f"{unit}: asks '{title}', the first run that can be asked for that judges it")
    if not wanted:
        return Confirm(None, [], lines)
    newest = max(wanted.values())
    return Confirm(order[newest], [t for t in nights if t in wanted], lines)


# -- reading ---------------------------------------------------------------------------------------


class Unread(Exception):
    """The hosted runs could not be read."""


def git(root: Path, *args: str) -> str:
    done = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise ValueError(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def first_parents(root: Path, head: str, since: dt.date) -> list[str]:
    """Main's first-parent commits since the day, oldest first."""
    return git(root, "rev-list", "--first-parent", "--reverse", f"--since={since.isoformat()}", head).split()


def claims_of(root: Path, order: list[str]) -> dict[str, list[str]]:
    """For each unit, the first-parent commits that landed a commit saying it repays it."""
    if not order:
        return {}
    pos = set(order)
    out: dict[str, list[str]] = {}
    base = f"{order[0]}^" if git(root, "rev-list", "--parents", "-n", "1", order[0]).split()[1:] else order[0]
    text = git(root, "log", "--format=%H%x00%B%x01", "--grep=^Repays: ", f"{base}..{order[-1]}")
    for chunk in text.split("\x01"):
        sha, _, message = chunk.strip("\n").partition("\x00")
        units = red_lanes.repays_of(message)
        if not sha or not units:
            continue
        landing = sha if sha in pos else next(
            (c for c in reversed(git(root, "rev-list", "--first-parent", "--ancestry-path",
                                     f"{sha}..{order[-1]}").split()) if c in pos), "")
        for unit in units:
            if landing:
                out.setdefault(unit, []).append(landing)
    return out


def file_history(root: Path, head: str, since: dt.date) -> list[tuple[str, list[str]]]:
    """The units of `deploy/red-lanes.json` at each first-parent commit that changed it, oldest first."""
    out: list[tuple[str, list[str]]] = []
    for line in git(root, "log", "--first-parent", "--reverse", "--format=%H %cs", f"--since={since.isoformat()}",
                    head, "--", red_lanes.RED_LANES).splitlines():
        sha, day = line.split()
        text = subprocess.run(["git", "-C", str(root), "show", f"{sha}:{red_lanes.RED_LANES}"],
                              capture_output=True, text=True).stdout or None
        rows, _ = red_lanes.load(text)
        out.append((day, [str(r.get("lane")) for r in rows]))
    return out


def observations(read, unit_ids: dict[tuple[str, str], str] | None = None) -> list[Seen]:
    """What one run (a `commit_verdict.RunRead`) says of each unit at the commit it judged."""
    import commit_verdict

    commit = commit_verdict.judged_commit(read.run)
    obs, ids = commit_verdict.observe(read._replace(head=None))
    unit_ids = unit_ids if unit_ids is not None else commit_verdict.unit_ids_of(read)
    job_ids = {str(j.get("name") or ""): j.get("id") for j in read.jobs}
    out: list[Seen] = []
    for row, got in obs.items():
        job_id, lane = ids[row]
        hosted = commit_verdict.uid_of(row, ids, unit_ids)
        for s in got:
            cut = bool(lane) and s.outcome == "cancelled"
            verdict = FAIL if s.outcome in commit_verdict.RED or cut else \
                PASS if s.outcome in commit_verdict.JUDGED + (commit_verdict.REUSED,) else None
            if verdict is None:
                continue
            out.append(Seen(unit_name(lane, job_id), commit, verdict, s.digest, s.run, s.attempt, row[1], hosted,
                            s.when, job_ids.get(row[1]) if s.outcome != commit_verdict.REUSED else None,
                            unjudged=cut))
    return out


def by_parts(s: Seen, parts: dict[str, list[str]] | None, failed: list[str] | None) -> list[Seen]:
    """What a step of a lane parted by its legs (`runci_plan.LEG_PARTED`) says of each part, the
    unit the fleet judges it by (`<lane>:<part>`, `runci_plan.leg_parts`): a hosted job runs the
    lane whole, and a red step kept as the lane's would hide a part that turns red under it. A
    green step is a pass of the lane and of each part. A red one is a fail of each part a failed
    leg (`failed`, `runci_plan.failed_legs`) belongs to and a pass of every other, since a
    ledger runs each leg whatever its siblings did; one whose failed legs are not known whole, or
    name a leg no part holds, stays the lane's. Each keeps the step's fingerprint: the lane's
    digest moves whenever a part's does, so it never takes a fail for a pass at new inputs, though
    a pass may wait for a digest the part alone would not have moved."""
    if not parts:
        return [s]
    if s.verdict == PASS:
        return [s] + [s._replace(unit=f"{s.unit}:{p}") for p in parts]
    owner = {leg: p for p, legs in parts.items() for leg in legs}
    if not failed or any(leg not in owner for leg in failed):
        return [s]
    return [s._replace(unit=f"{s.unit}:{p}", verdict=FAIL if any(owner[leg] == p for leg in failed) else PASS,
                       legs=tuple(leg for leg in failed if owner[leg] == p)) for p in parts]


def part_reader(log_of: Callable[[int], str | None],
                show: Callable[[str, str], str | None]) -> Callable[[Seen], list[Seen]]:
    """`by_parts` over the runs read: each lane's parts read from the dispatch script at the
    commit judged, and the failed legs from the log of the job that ran the red step (`log_of`,
    by the job's id; None when it cannot be read), each read once."""
    import runci_plan

    parts_at: dict[str, dict[str, dict[str, list[str]]]] = {}
    logs: dict[int, str | None] = {}

    def split(s: Seen) -> list[Seen]:
        if s.unit not in runci_plan.LEG_PARTED:
            return [s]
        if s.commit not in parts_at:
            text = show(s.commit, str(runci_plan.RUNCI))
            parts_at[s.commit] = {lane: runci_plan.leg_parts(body)
                                  for lane, body in runci_plan.lane_bodies(text).items()
                                  if lane in runci_plan.LEG_PARTED} if text else {}
        parts = parts_at[s.commit].get(s.unit)
        failed = None
        if s.verdict == FAIL and parts and s.job_id is not None:
            if s.job_id not in logs:
                logs[s.job_id] = log_of(s.job_id)
            log = logs[s.job_id]
            failed = runci_plan.failed_legs(log, s.unit) if log is not None else None
        return by_parts(s, parts, failed)

    return split


def read_runs(root: Path, repo: str, since: dt.date, order: list[str]) -> tuple[dict[str, list[Seen]], list[str]]:
    """Every unit's observations in the finished runs of main since the day, and what could not be
    read of a single run. Unread when the run lists cannot be read."""
    import commit_verdict
    import lane_verdicts
    import plan_store

    fetch = commit_verdict.KeptFetch(commit_verdict.gh_fetch, plan_store.store(commit_verdict.API_STORE, checkout=root))
    show = commit_verdict.git_show(root)
    nights = show(order[-1], commit_verdict.NIGHTS) if order else None
    dispatched = commit_verdict.kinds_of(nights) if nights else {}
    pos = set(order)

    def log_of(job_id: int) -> str | None:
        try:
            return commit_verdict.job_log(repo, job_id)
        except commit_verdict.Unreadable as why:
            print(f"red-life: the log of job {job_id} is not read: {why}", file=sys.stderr)
            return None

    split = part_reader(log_of, show)
    seen: dict[str, list[Seen]] = {}
    unread: list[str] = []
    for wf in lane_verdicts.WORKFLOWS:
        path = f"{commit_verdict.WORKFLOW_DIR}/{wf}"
        runs: list[dict] = []
        page = 1
        try:
            while True:
                got = json.loads(fetch(f"repos/{repo}/actions/workflows/{wf}/runs?branch=main"
                                       f"&created=%3E%3D{since.isoformat()}&per_page=100&page={page}"))
                runs += got.get("workflow_runs") or []
                if len(got.get("workflow_runs") or []) < 100:
                    break
                page += 1
        except (commit_verdict.Unreadable, ValueError, AttributeError) as err:
            raise Unread(f"the runs of {wf}: {err}") from err
        for run in runs:
            if run.get("status") != "completed" or commit_verdict.judged_commit(run) not in pos:
                continue
            head = str(run.get("head_sha") or "")
            text = show(head, path)
            doc = commit_verdict.workflow_doc(text) if text else {}
            kinds = commit_verdict.contexts_of(wf, doc, dispatched)
            kind = commit_verdict.kind_of_run(run, kinds)
            if kind is None or not doc:
                continue
            try:
                read = commit_verdict.RunRead(run, wf, kind, commit_verdict.read_jobs(fetch, repo, int(run["id"])),
                                              commit_verdict.read_plan(fetch, repo, int(run["id"])), doc)
            except commit_verdict.Unreadable as err:
                unread.append(f"run {run.get('id')}: {err}")
                continue
            for s in observations(read):
                for each in split(s):
                    seen.setdefault(each.unit, []).append(each)
    return seen, unread


def failed_tests(log: str, layer: str) -> list[str]:
    """The tests a job's log says the legs of `layer` failed (`test_legs.FAILED` rows), first seen
    first, each name as the leg wrote it: the test case is `<unit> :: <name>` (red-lifecycle.md 10)."""
    row = re.compile(re.escape(red_lanes.test_legs.FAILED) + r": (\S+) (.*\S)\s*$")
    out: list[str] = []
    for line in log.splitlines():
        m = row.search(line)
        if not m or m.group(1) != layer:
            continue
        _label, sep, name = m.group(2).rpartition(red_lanes.test_legs.SEP)
        if sep and re.fullmatch(red_lanes.TEST_NAME, name) and name not in out:
            out.append(name)
    return out


def first_failure(annotations: list[dict]) -> str:
    """The first failure annotation's title and the first line of its message."""
    for a in annotations:
        if isinstance(a, dict) and a.get("annotation_level") == "failure":
            message = str(a.get("message") or "").strip().splitlines()
            return ": ".join(x for x in (str(a.get("title") or "").strip(), message[0].strip() if message else "") if x)
    return ""


def job_evidence(repo: str) -> Callable[[Seen], dict]:
    """What an observation's failed job says of its red: `line`, its first error annotation's
    first line, and for a lane step `tests`, the tests its log says the lane's legs failed. What
    cannot be read is left out, never invented."""
    import commit_verdict

    def evidence(s: Seen) -> dict:
        out: dict = {}
        if s.job_id is None:
            return out
        try:
            got = json.loads(commit_verdict.gh_fetch(f"repos/{repo}/check-runs/{s.job_id}/annotations?per_page=50"))
            out["line"] = first_failure(got if isinstance(got, list) else [])
        except (commit_verdict.Unreadable, ValueError):
            pass
        if not s.unit.startswith(f"{red_lanes.JOB}:"):
            try:
                log = commit_verdict.job_log(repo, s.job_id)
                if log is not None:
                    out["tests"] = failed_tests(log, red_lanes.lane_of(s.unit))
            except commit_verdict.Unreadable as why:
                print(f"red-life: the log of job {s.job_id} is not read: {why}", file=sys.stderr)
        return out

    return evidence


def quarantine_reader(root: Path, today: dt.date) -> Callable[[str, str], bool]:
    import quarantine_gate

    path = root / quarantine_gate.QUARANTINE
    entries, _ = quarantine_gate.load(path.read_text(encoding="utf-8") if path.is_file() else None)
    return lambda unit, digest: quarantine_gate.active(entries, unit, digest, today) is not None


# -- commands --------------------------------------------------------------------------------------


def read_all(root: Path, repo: str, days: int, today: dt.date) -> tuple[list[str], dict[str, list[Seen]],
                                                                           dict[str, list[str]], list[str]]:
    since = today - dt.timedelta(days=days)
    order = first_parents(root, "HEAD", since)
    seen, unread = read_runs(root, repo, since, order)
    return order, seen, claims_of(root, order), unread


def cmd_read(root: Path, repo: str, days: int, as_json: bool, today: dt.date) -> int:
    path = root / red_lanes.RED_LANES
    rows, problems = red_lanes.load(path.read_text(encoding="utf-8") if path.is_file() else None)
    if problems:
        print(f"red-life: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    try:
        order, seen, claims, unread = read_all(root, repo, days, today)
    except (Unread, ValueError) as err:
        print(f"red-life: the runs could not be read: {err}", file=sys.stderr)
        return EXIT_UNREAD
    states = [(row, life(row, order, seen.get(str(row.get("lane")), []), claims.get(str(row.get("lane")), [])))
              for row in rows]
    again = recurred(file_history(root, "HEAD", today - dt.timedelta(days=days + RECUR_DAYS)))
    counts = summary(states, again)
    if as_json:
        print(json.dumps({"schema": SCHEMA, "summary": counts, "unread": unread,
                          "rows": [{**row, "state": got.state, "why": got.why, "claim": got.claim or None,
                                    "decided_at": got.at or None, "decided_by": got.run,
                                    "recurred": str(row.get("lane")) in again} for row, got in states]},
                         sort_keys=True))
    else:
        print(summary_line(counts))
        for row, got in states:
            print("  " + row_line(row, got) + ("  (recurred)" if str(row.get("lane")) in again else ""))
        for line in unread:
            print(f"  unread: {line}")
    return EXIT_PARTIAL if unread else EXIT_OK


def cmd_sheriff(root: Path, repo: str | None, days: int, apply: bool, today: dt.date, land: bool = False) -> int:
    import lane_decl

    path = root / WRITES
    text = path.read_text(encoding="utf-8") if path.is_file() else None
    _, problems = red_lanes.load(text)
    if problems:
        print(f"red-sheriff: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    def read() -> Sheriffed:
        import commit_verdict

        named = repo or commit_verdict.origin_repo(root)
        order, seen, claims, unread = read_all(root, named, days, today)
        if unread:
            raise Unread("; ".join(unread[:3]) + (f" and {len(unread) - 3} more" if len(unread) > 3 else ""))
        lane_ids = set(lane_decl.ids((root / lane_decl.DECL_PATH).read_text(encoding="utf-8")))
        return sheriff(text, order, seen, claims, today, quarantine_reader(root, today), lane_ids,
                       red_lanes.hosted_jobs(root), job_evidence(named))

    got, said = sheriffed(text, read, today)
    for line in said:
        print(line)
    if land:
        got = got._replace(text=landed_text(text, got.text))
        rc, why = land_change(root, WRITES, SHERIFF_BRANCH, got.text, land_message(text, got), submit_item)
        print(f"red-sheriff: {why}")
        return rc
    if apply and got.text != (text or ""):
        path.write_text(got.text, encoding="utf-8")
    elif not apply and got.text != (text or ""):
        print("red-sheriff: would write the file (dry run)")
    return EXIT_OK


#: The subject of the sheriff's item.
LAND_SUBJECT = "chore(ci): Write the red rows main's hosted runs show"
#: A commit message's longest line, in bytes (COMMIT_FORMAT.md).
LINE_BYTES = 72


def _bullet(what: str, units: list[str]) -> str:
    """`- <what> <units>`, as many units as fit a line, the rest counted."""
    shown: list[str] = []
    for i, unit in enumerate(units):
        rest = len(units) - i - 1
        line = f"- {what} {', '.join(shown + [unit])}" + (f" and {rest} more" if rest else "")
        if len(line.encode()) > LINE_BYTES:
            break
        shown.append(unit)
    if not shown:
        return f"- {what} {len(units)} unit(s)"[:LINE_BYTES]
    rest = len(units) - len(shown)
    return f"- {what} {', '.join(shown)}" + (f" and {rest} more" if rest else "")


def landed_text(before: str | None, after: str) -> str:
    """What `--land` writes: `after`, except that a note already standing is kept when only its
    words changed. A failed reading's reason varies from one reading to the next (an HTTP status, a
    count of runs), and landing each wording would be an item an hour that says nothing new; the note
    says the runs are unread and since when, and the journal of each reading says why."""
    held, note = red_lanes.sheriff_of(before), red_lanes.sheriff_of(after)
    if not (held and note) or before is None:
        return after
    rows_after, _ = red_lanes.load(after)
    rows_before, _ = red_lanes.load(before)
    if rows_after != rows_before:
        return after
    return red_lanes.with_sheriff(after, held.get("unread"), str(held.get("since")))


def land_message(before: str | None, got: Sheriffed) -> str:
    """The message of the sheriff's item: what it opens, what it closes, and the note, a bullet each;
    a function of the change alone, so one reading writes one message."""
    bullets = []
    if got.opened:
        bullets.append(_bullet("opens", [str(r["lane"]) for r in got.opened]))
    if got.closed:
        bullets.append(_bullet("closes", [unit for unit, _ in got.closed]))
    note, was = red_lanes.sheriff_of(got.text), red_lanes.sheriff_of(before)
    if note and note != was:
        bullets.append(f"- the runs could not be read: {note.get('unread', '')}"[:LINE_BYTES].rstrip())
    elif was and not note:
        bullets.append("- the runs read again, so the note of the unread reading goes")
    return LAND_SUBJECT + "\n\n" + "\n".join(bullets or ["- no row changes, only the file's form"]) + "\n"


def land_item(said: str) -> str | None:
    """The item `scripts/land.sh` says it submitted (`LAND_ITEM=<id>`), or None."""
    found = re.findall(r"^LAND_ITEM=(\S+)$", said, re.M)
    return found[-1] if found else None


def submit_item(root: Path, commit: str) -> int:
    """Submits `commit`, the checkout's, to the landing queue, as a session does (`scripts/land.sh`), and
    waits for its end (`--wait`): the next reading is then of a main that holds this one's rows or
    of one that returned them, never of one with this item still open, which would submit them twice.
    The exit is the wait's (0 landed, 1 returned), or the submission's when nothing was submitted."""
    done = subprocess.run(["bash", "scripts/land.sh", "--commit", commit], cwd=root, check=False,
                          capture_output=True, text=True)
    sys.stdout.write(done.stdout + done.stderr)
    item = land_item(done.stdout)
    if done.returncode != 0 or item is None:
        return done.returncode or EXIT_USAGE
    return subprocess.run(["bash", "scripts/land.sh", "--wait", item], cwd=root, check=False).returncode


def land_change(root: Path, file: str, branch: str, text: str, message: str,
                submit: Callable[[Path, str], int]) -> tuple[int, str]:
    """A sheriff's `--land` (this one's of WRITES, perf_landings.py's of its register): `file`, relative to
    `root`, written as `text`, committed alone on the branch `<branch>-<the commit it is read at>`, and
    submitted (`submit`), when it differs from the checkout's; nothing when it does not, so a reading
    that changes nothing lands nothing. The checkout must be clean: what is committed is the sheriff's
    reading and nothing else."""
    path = root / file
    if git(root, "status", "--porcelain").strip():
        return EXIT_USAGE, "the checkout is not clean, so its change would not be the sheriff's alone"
    if (path.read_text(encoding="utf-8") if path.is_file() else "") == text:
        return EXIT_OK, "no row changes: nothing to land"
    base = git(root, "rev-parse", "HEAD").strip()
    git(root, "switch", "-q", "-C", f"{branch}-{base[:12]}")
    path.write_text(text, encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix=f"{branch}-") as scratch:
        msg = Path(scratch) / "message"
        msg.write_text(message, encoding="utf-8")
        git(root, "commit", "-q", "-F", str(msg), "--", file)
    rc = submit(root, git(root, "rev-parse", "HEAD").strip())
    return rc, f"submitted the rows read at {base[:12]} to the landing queue (land.sh exit {rc})"


def sheriffed(text: str | None, read: Callable[[], Sheriffed], today: dt.date) -> tuple[Sheriffed, list[str]]:
    """The sheriff's file and what it says: `read()`'s reading, or, when the runs cannot be read
    (any failure of the reading), the rows as they are with the reason in the file's note."""
    try:
        got = read()
    except Exception as err:  # noqa: BLE001 -- any failure to read is no verdict, and holds no landing
        why = f"{type(err).__name__}: {err}".splitlines()[0][:LINE_MAX]
        return (Sheriffed(red_lanes.with_sheriff(text, why, today.isoformat()), [], [], []),
                [f"red-sheriff: the hosted runs could not be read, no row changed: {why}"])
    said: list[str] = []
    for row in got.opened:
        said.append(f"red-sheriff: opens {row['lane']} red since {row['tip'][:12]} (run {row['evidence']['run']})")
    for unit, why in got.closed:
        said.append(f"red-sheriff: closes {unit}: {why.state}, {why.why} (run {why.run})")
    for line in got.skipped:
        said.append(f"red-sheriff: no row for {line}")
    return got, said


def covered_runs(repo: str, since_h: int) -> list[tuple[str, str]]:
    """(title, commit) of each ask made in the last `since_h` hours, whatever became of it, and of
    each asked run or night in flight: an ask answered by a run that judged nothing is asked again
    only after that."""
    import night_dispatch as nd

    now = dt.datetime.now(dt.timezone.utc)
    out: list[tuple[str, str]] = []
    for a in nd.asks_of(nd.read_dispatched(repo, nd.DISPATCHER, nd.ASKS_READ)):
        if (now - nd._when(a.created_at)).total_seconds() <= since_h * 3600:
            out += [(title, a.sha) for title in a.titles]
    for workflow in sorted({night.workflow for night in nd.ASKABLE}):
        for run in nd.read_dispatched(repo, workflow):
            if run.get("status") not in nd.IN_FLIGHT:
                continue
            title = str(run.get("display_title") or "")
            asked = re.fullmatch(r"(.+) @ ([0-9a-f]{40})", title)
            if asked:
                out.append((asked.group(1), asked.group(2)))
            else:
                out += [(night.title, str(run.get("head_sha") or "")) for night in nd.ASKABLE
                        if night.workflow == workflow and nd.is_night(run, night)]
    return out


def cmd_confirm(root: Path, repo: str, days: int, apply: bool, today: dt.date) -> int:
    import commit_verdict
    import lane_verdicts
    import night_dispatch as nd

    path = root / red_lanes.RED_LANES
    rows, problems = red_lanes.load(path.read_text(encoding="utf-8") if path.is_file() else None)
    if problems:
        print(f"red-confirm: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    try:
        order = first_parents(root, "HEAD", today - dt.timedelta(days=days))
        claims = claims_of(root, order)
        pos = {c: i for i, c in enumerate(order)}
        landings = [c for row in rows for c in claims.get(str(row.get("lane")), []) if c in pos]
        if not landings:
            print("red-confirm: no repay of a red has landed")
            return EXIT_OK
        # Whether a run judged a unit at its repay or later is read from the runs since the oldest
        # repay alone: an hourly reading of every run of the window would spend the token's quota.
        oldest = min(landings, key=lambda c: pos[c])
        since = dt.date.fromisoformat(git(root, "show", "-s", "--format=%cs", oldest).strip())
        seen, _unread = read_runs(root, repo, since, order)
        claimed = [(str(row.get("lane")), got.claim) for row in rows
                   if (got := life(row, order, seen.get(str(row.get("lane")), []),
                                   claims.get(str(row.get("lane")), []))).state == CLAIMED]
        if not claimed:
            print("red-confirm: a run has judged each repay that landed")
            return EXIT_OK
        dispatched = commit_verdict.kinds_of((root / commit_verdict.NIGHTS).read_text(encoding="utf-8"))
        owed = []
        for wf in lane_verdicts.WORKFLOWS:
            doc = commit_verdict.workflow_doc((root / commit_verdict.WORKFLOW_DIR / wf).read_text(encoding="utf-8"))
            owed += commit_verdict.owed(wf, doc, commit_verdict.contexts_of(wf, doc, dispatched))
        got = confirmation(claimed, kinds_by_unit(owed), [n.title for n in nd.CANDIDATE],
                           {n.title for n in nd.CHANGES}, commit_verdict.PUSH, order,
                           covered_runs(repo, nd.PERIOD_H))
    except (Unread, ValueError, OSError, subprocess.CalledProcessError) as err:
        print(f"red-confirm: the runs could not be read: {err}", file=sys.stderr)
        return EXIT_UNREAD
    for line in got.lines:
        print(f"red-confirm: {line}")
    if got.sha is None:
        return EXIT_OK
    return nd.ask(repo, got.sha, got.titles, apply)


#: The mark of the last landing `--forms` read, in the clone's git directory (machine-local).
FORMS_MARK = "wz-land-forms-read"
#: The subject of the item of `--forms`.
FORMS_SUBJECT = "chore(ci): Write the rows of forms red after their landing"
#: What separates a form row's command from the error in its note.
FORMS_NOTE = " -- does not compile after its landing: "


def landed_item(root: Path, landing: str) -> tuple[str, str]:
    """A landing's item and who owns a red it left: (its Change-Id or "", the owner's words). The
    queue lands an item as a merge whose second parent is the item's commit; a landing that is no
    merge is its own item. The branches of this clone that hold the item are named when there are."""
    parents = git(root, "rev-list", "--parents", "-n", "1", landing).split()
    item = parents[2] if len(parents) > 2 else landing
    message = git(root, "log", "-1", "--format=%B", item)
    subject = message.strip().splitlines()[0] if message.strip() else ""
    change = next((m.group(1) for m in re.finditer(r"^Change-Id: (I[0-9a-f]{40})\s*$", message, re.M)), "")
    branches = [b for b in git(root, "branch", "--format=%(refname:short)", "--contains", item).split()
                if not b.startswith(SHERIFF_BRANCH)][:3]
    return change, (f"the item {item[:12]} ({subject})" + (f", branch {', '.join(branches)}" if branches else ""))


class Formed(NamedTuple):
    text: str
    opened: list[dict]
    closed: list[str]
    said: list[str]


def forms_rows(text: str | None, tip: str, tree: str, asked: dict[str, tuple[object, str, str, str]],
               ran, today: dt.date) -> Formed:
    """The file after a reading of the landings' forms (`--forms`): `asked` each form's unit id with
    (the form, the landing that first asked for it, its item's Change-Id, its owner), `ran` what the set
    said of those forms and of the open form rows' (`leg_forms.Ran`), compiled at `tip` (whose tree is
    `tree`). A form that fails opens a row, one an open row holds that passes closes it, and a form the
    set did not measure changes nothing."""
    import leg_forms  # noqa: PLC0415 -- the forms are read only in this mode

    rows, problems = red_lanes.load(text)
    if problems:
        raise ValueError("; ".join(problems))
    out = text or red_lanes._text([])
    opened: list[dict] = []
    closed: list[str] = []
    said: list[str] = []
    measured = {name: row.get("exit") for name, row in ran.results.items()}
    for row in rows:
        unit = str(row.get("lane"))
        if row.get("source") != "land" or unit not in measured:
            continue
        if measured[unit] == 0:
            out = red_lanes.opened(out, unit)
            closed.append(unit)
            said.append(f"red-sheriff: closes {unit}: its form compiles at {tip[:12]}")
    for unit, (form, landing, change, owner) in sorted(asked.items()):
        if red_lanes.row_of(rows, unit) is not None:
            continue
        broke = leg_forms.failed([(0, form, 0)], ran)
        if not broke:
            continue
        error = broke[0][2] or "the compiler's first error was not kept"
        row = {"lane": unit, "digest": hashlib.sha256(f"{tree}\0{form.command()}".encode()).hexdigest(),
               "tip": landing, "culprit": change or None, "since": today.isoformat(),
               "note": f"{form.command()}{FORMS_NOTE}{error}", "owner": owner, "source": "land"}
        out = red_lanes.closed(out, row)
        opened.append(row)
        said.append(f"red-sheriff: opens {unit}, asked by {landing[:12]}: {error}")
    return Formed(out, opened, closed, said)


def forms_message(got: Formed) -> str:
    """The message of the item of `--forms`: what it opens and what it closes, a bullet each."""
    bullets = []
    if got.opened:
        bullets.append(_bullet("opens", [str(r["lane"]) for r in got.opened]))
    if got.closed:
        bullets.append(_bullet("closes", got.closed))
    return FORMS_SUBJECT + "\n\n" + "\n".join(bullets or ["- no row changes, only the file's form"]) + "\n"


def forms_asked(landings: list[str], report_of, item_of) -> dict[str, tuple[object, str, str, str]]:
    """{a form's unit id: (the form, the first landing that asks for it, its item's Change-Id, its owner)}
    of every form the change of each landing asks for (`report_of`, a `leg_forms.Report`)."""
    asked: dict[str, tuple[object, str, str, str]] = {}
    for landing in landings:
        every = report_of(landing).part()
        if every:
            change, owner = item_of(landing)
            for _, form, _ in every:
                asked.setdefault(form.unit_id(), (form, landing, change, owner))
    return asked


def cmd_forms(root: Path, apply: bool, land: bool, today: dt.date, run=None) -> int:
    import leg_forms  # noqa: PLC0415 -- the forms are read only in this mode

    run = run or leg_forms.bx_run
    path = root / WRITES
    text = path.read_text(encoding="utf-8") if path.is_file() else None
    rows, problems = red_lanes.load(text)
    if problems:
        print(f"red-sheriff: {'; '.join(problems)}", file=sys.stderr)
        return EXIT_USAGE
    mark = Path(git(root, "rev-parse", "--path-format=absolute", "--git-common-dir").strip()) / FORMS_MARK
    tip = git(root, "rev-parse", "HEAD").strip()
    last = mark.read_text(encoding="utf-8").strip() if mark.is_file() else ""
    known = bool(last) and subprocess.run(["git", "-C", str(root), "merge-base", "--is-ancestor", last, tip],
                                          check=False).returncode == 0
    landings = git(root, "rev-list", "--first-parent", "--reverse", f"{last}..{tip}").split() if known else [tip]

    def report_of(landing: str) -> leg_forms.Report:
        tip_tree, base_tree, changed = leg_forms.of_range(root, f"{landing}^1..{landing}")
        return leg_forms.forms(tip_tree, base_tree, changed, tip_tree.text(leg_forms.row_table.LEGS_TABLE) or "")

    try:
        asked = forms_asked(landings, report_of, lambda landing: landed_item(root, landing))
    except (leg_forms.GitError, leg_forms.Unread, ValueError) as err:
        print(f"red-sheriff: the forms of the {len(landings)} landing(s) to {tip[:12]} could not be read: {err}",
              file=sys.stderr)
        return EXIT_UNREAD
    again = {str(r["lane"]): leg_forms.Form.of_command(str(r.get("note", "")).split(FORMS_NOTE, 1)[0])
             for r in rows if r.get("source") == "land"}
    tree_of_tip = leg_forms.GitTree(root, tip)
    units = {unit: leg_forms.unit(form, tree_of_tip) for unit, form in again.items() if form is not None}
    units.update({unit: leg_forms.unit(form, tree_of_tip) for unit, (form, _, _, _) in asked.items()})
    print(f"red-sheriff: {len(landings)} landing(s) read, {len(asked)} form(s) asked, "
          f"{len(again)} open form row(s), compiled at {tip[:12]}")
    if units:
        ran = run(root, tip, list(units.values()))
        if ran.status not in (0, 1):
            print(f"red-sheriff: the forms' set ended {ran.status}: not every form was measured", file=sys.stderr)
    else:
        ran = leg_forms.Ran(0, {}, {})
    tree = git(root, "rev-parse", f"{tip}^{{tree}}").strip()
    try:
        got = forms_rows(text, tip, tree, asked, ran, today)
    except ValueError as err:
        print(f"red-sheriff: {err}", file=sys.stderr)
        return EXIT_USAGE
    for line in got.said:
        print(line)
    if ran.status in (0, 1):
        mark.write_text(tip + "\n", encoding="utf-8")
    if land:
        rc, why = land_change(root, WRITES, f"{SHERIFF_BRANCH}-forms", got.text, forms_message(got), submit_item)
        print(f"red-sheriff: {why}")
        return rc
    if apply and got.text != (text or ""):
        path.write_text(got.text, encoding="utf-8")
    elif not apply and got.text != (text or ""):
        print("red-sheriff: would write the file (dry run)")
    return EXIT_OK


def cmd_own(root: Path, unit: str, owner: str) -> int:
    path = root / red_lanes.RED_LANES
    try:
        text = owned(path.read_text(encoding="utf-8") if path.is_file() else None, unit, owner)
    except ValueError as err:
        print(f"red-life: {err}", file=sys.stderr)
        return EXIT_USAGE
    path.write_text(text, encoding="utf-8")
    print(f"red-life: {unit} is owned by {owner}")
    return EXIT_OK


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f" ({detail})"))
        if not ok:
            failures.append(name)

    order = [f"{i}" * 40 for i in range(8)]
    c = order
    red_d, new_d = "a" * 64, "b" * 64

    def s(commit: str, verdict: str, digest: str | None = red_d, run: int = 1, unit: str = "Z8",
          when: str = "2026-12-09T00:00:00Z") -> Seen:
        return Seen(unit, commit, verdict, digest, run, 1, "test", f"test/{unit}", when, 900 + run)

    row = {"lane": "Z8", "digest": red_d, "tip": c[1], "culprit": None, "since": "2026-12-09", "source": "hosted"}
    fails = [s(c[1], FAIL, run=1), s(c[2], FAIL, run=2)]
    # Red when a state is read off the wrong observation, or a retry or an unread pass closes a red.
    cases = [
        ("a red with no repay and no pass since is open", fails, [], OPEN),
        ("a repay landed with no run since is claimed", fails, [c[3]], CLAIMED),
        ("a pass at new inputs after the repay is verified", fails + [s(c[4], PASS, new_d, 3)], [c[3]], VERIFIED),
        ("a fail after the repay is still red", fails + [s(c[4], FAIL, new_d, 3)], [c[3]], STILL_RED),
        ("a pass after the repay at inputs it failed at is a flake, not a repair",
         fails + [s(c[4], PASS, red_d, 3)], [c[3]], FLAKY),
        ("a fail and a pass after the repay at one commit are still red",
         fails + [s(c[4], PASS, new_d, 3), s(c[4], FAIL, new_d, 4)], [c[3]], STILL_RED),
        ("a retry that passes after a fail at one commit leaves it still red",
         fails + [s(c[4], FAIL, new_d, 3), s(c[4], PASS, new_d, 4)], [c[3]], STILL_RED),
        ("a pass whose inputs were not read closes nothing", fails + [s(c[4], PASS, None, 3)], [c[3]], CLAIMED),
        ("a pass and a fail at one commit, no repay, is flaky", fails + [s(c[2], PASS, red_d, 3)], [], FLAKY),
        ("a retry's pass with no repay is flaky", fails + [s(c[3], PASS, red_d, 3)], [], FLAKY),
        ("a pass at new inputs with no repay clears it", fails + [s(c[4], PASS, new_d, 3)], [], CLEARED),
        ("a repay landed before the red is no repay of it", fails, [c[0]], OPEN),
        ("a later repay is the one judged", fails + [s(c[4], FAIL, new_d, 3), s(c[6], PASS, "c" * 64, 4)],
         [c[3], c[5]], VERIFIED),
    ]
    for name, seen, claims, want in cases:
        got = life(row, order, seen, claims)
        expect(name, got.state == want, got)
    got = life(row, order, fails + [s(c[4], PASS, new_d, 3)], [c[3]])
    expect("a verified red names the repay and the run that judged it",
           got.claim == c[3] and got.at == c[4] and got.run == 3, got)
    expect("the red of the newest verdict starts at the first fail after the last pass",
           red_streak(by_commit([s(c[0], PASS), s(c[1], FAIL), s(c[3], FAIL)], order))[0] == c[1]
           and red_streak(by_commit([s(c[1], FAIL), s(c[2], PASS)], order)) is None
           and red_streak([]) is None)
    # Red when a reopening within the window is missed, or one outside it, or a closing alone, counts.
    expect("a row opened again within RECUR_DAYS recurs",
           recurred([("2026-12-01", ["A", "B"]), ("2026-12-03", ["B"]), ("2026-12-05", ["A", "B"])]) == {"A"})
    expect("one opened again after RECUR_DAYS, or closed for good, does not",
           recurred([("2026-11-01", ["A"]), ("2026-11-02", []), ("2026-12-05", ["A"])]) == set()
           and recurred([("2026-12-01", ["A"]), ("2026-12-02", [])]) == set())

    lanes = {"Z8", "C1", "Q1", "N1"}
    postsubmit_row = {"lane": "C1", "digest": red_d, "tip": c[1], "culprit": None, "since": "2026-12-09"}
    owned_row = {**row, "lane": "Q1", "owner": "reds-1210"}
    text = red_lanes.with_sheriff(red_lanes.closed(red_lanes.closed(red_lanes.closed(None, row), postsubmit_row),
                                                   owned_row), "gh: HTTP 502", "2026-12-08")
    seen = {"Z8": fails + [s(c[4], PASS, new_d, 3)],
            "C1": [s(c[1], FAIL, unit="C1"), s(c[4], PASS, new_d, 3, unit="C1")],
            "Q1": [s(c[1], FAIL, unit="Q1")],
            "N1": [s(c[0], PASS, unit="N1"), s(c[2], FAIL, unit="N1", run=7, when="2026-12-10T01:00:00Z"),
                   s(c[3], FAIL, new_d, unit="N1", run=8)],
            "job:w": [s(c[2], FAIL, unit="job:w")],
            "P1": [s(c[2], FAIL, None, unit="P1")],
            "G1": [s(c[1], FAIL, unit="G1"), s(c[2], PASS, new_d, unit="G1")]}
    got = sheriff(text, order, seen, {"Z8": [c[3]]}, dt.date(2026, 12, 10),
                  lambda unit, _d: unit == "job:w", lanes, {"w": ["ci.yml"]},
                  lambda o: {"line": f"[A4-3] run {o.run}", "tests": ["wz-x|src/lib.rs|a::two"]})
    rows, _ = red_lanes.load(got.text)
    by = {r["lane"]: r for r in rows}
    # Red when a verified hosted row stays, a fleet row is touched, or an owner is lost.
    expect("the sheriff closes a verified hosted row, keeps a fleet row, and keeps an owner",
           "Z8" not in by and "C1" in by and by.get("Q1", {}).get("owner") == "reds-1210"
           and [u for u, _ in got.closed] == ["Z8"], (sorted(by), got.closed))
    n1 = by.get("N1", {})
    # Red when a new red's row names the wrong tip, digest, day or evidence.
    expect("the sheriff opens a row of a new red at its first red commit, with its newest fingerprint and "
           "the first red's evidence",
           n1.get("tip") == c[2] and n1.get("digest") == new_d and n1.get("since") == "2026-12-10"
           and n1.get("source") == "hosted" and n1.get("culprit") is None
           and n1.get("evidence") == {"run": 7, "job": "test", "unit": "test/N1", "line": "[A4-3] run 7",
                                      "tests": ["wz-x|src/lib.rs|a::two"]}, n1)
    expect("no row for a quarantined unit, a unit with no fingerprint read, or one green now",
           "job:w" not in by and "P1" not in by and "G1" not in by
           and any("quarantine" in x for x in got.skipped) and any("no fingerprint" in x for x in got.skipped),
           got.skipped)
    expect("a reading that succeeds removes the sheriff's note, and the file it writes holds",
           red_lanes.sheriff_of(got.text) is None and red_lanes.check(json.loads(got.text), lanes) == [],
           red_lanes.check(json.loads(got.text), lanes))
    again = sheriff(got.text, order, seen, {"Z8": [c[3]]}, dt.date(2026, 12, 10), lambda *_: False, lanes,
                    {"w": ["ci.yml"]}, lambda o: {})
    expect("a second reading of the same runs opens nothing it opened", "N1" not in [r["lane"] for r in again.opened],
           again.opened)
    # No verdict is red: a step cut while it ran opens its row like a fail, and a later pass at the
    # same inputs clears it, since a cut step failed at no inputs. Red if a cut step is read as
    # nothing, or as a fail at its inputs (the pass would then read as a retry and close nothing).
    cut_seen = [s(c[2], FAIL, red_d, unit="Z8")._replace(unjudged=True)]
    cut_row = {**row, "tip": c[2]}
    expect("a step cut while it ran is a red, and a pass after it at the same inputs clears it",
           red_streak(by_commit(cut_seen, order))[0] == c[2]
           and life(cut_row, order, cut_seen + [s(c[3], PASS, red_d, 3)], []).state == CLEARED
           and life(cut_row, order, cut_seen + [s(c[2], FAIL, red_d, 2), s(c[3], PASS, red_d, 3)], []).state == FLAKY,
           life(cut_row, order, cut_seen + [s(c[3], PASS, red_d, 3)], []))
    # The owners table names each red the sheriff opens by its area, and a row already owned keeps its
    # owner. Red if a night's red is opened with no owner while the table names one.
    owned_text = red_lanes._text([owned_row], None, {"*": "reds", "N*": "n-area", "job:x": "x-area"})
    cut_owned = sheriff(owned_text, order, {"N1": seen["N1"], "Z8": cut_seen, "Q1": seen["Q1"]}, {},
                        dt.date(2026, 12, 10), lambda *_: False, lanes, {}, lambda o: {})
    owned_by = {r["lane"]: r.get("owner") for r in red_lanes.load(cut_owned.text)[0]}
    z8_cut = red_lanes.row_of(red_lanes.load(cut_owned.text)[0], "Z8") or {}
    expect("a red the sheriff opens is owned by its area, and an owned row keeps its owner",
           owned_by == {"N1": "n-area", "Z8": "reds", "Q1": "reds-1210"}
           and red_lanes.owners_of(cut_owned.text) == {"*": "reds", "N*": "n-area", "job:x": "x-area"}, owned_by)
    expect("a cut step's row says it has no verdict",
           z8_cut.get("evidence", {}).get("line") == "no verdict: the step was cancelled while it ran", z8_cut)

    # The landings' forms: a form that fails opens a row owned by the landing that asked for it,
    # an open row whose form compiles closes, and a form the set did not measure changes nothing.
    # Red if a red form waits for someone to name it, or a row closes on no measurement.
    import leg_forms

    broken = leg_forms.Form("crates", "", "wz-capi-coop", ("pipeline",))
    fine = leg_forms.Form("crates", "", "wz-capi-coop", ())
    unread = leg_forms.Form("crates", "", "wz-session-core", ("x",))
    open_form = leg_forms.Form("crates", "", "wz-zenoh", ("y",))
    open_row = {"lane": open_form.unit_id(), "digest": red_d, "tip": c[1], "culprit": None, "since": "2026-12-18",
                "note": f"{open_form.command()}{FORMS_NOTE}error: x", "owner": "the item 111111111111 (a)",
                "source": "land"}
    asked = {f.unit_id(): (f, c[3], "I" + "c" * 40, "the item 8ebb4494afa0 (refactor(capi-coop): x)")
             for f in (broken, fine, unread)}
    # A batch is cut as a whole and each landing of it is read alone: red if a landing's own first forms
    # are taken for compiled, for its first may be the batch's last.
    reports = {c[2]: leg_forms.Report([(fine, 2)], {}, set(), [], {}, [], 9),
               c[3]: leg_forms.Report([(broken, 3), (fine, 1)], {}, set(), [], {}, [], 9),
               c[4]: leg_forms.Report([], {}, set(), [], {}, [], 0)}
    of_batch = forms_asked([c[2], c[3], c[4]], reports.__getitem__, lambda landing: (f"I{landing}", f"the item {landing}"))
    expect("every form of each landing is asked, the first landing that asks for one its own",
           {unit: row[1:] for unit, row in of_batch.items()}
           == {fine.unit_id(): (c[2], f"I{c[2]}", f"the item {c[2]}"),
               broken.unit_id(): (c[3], f"I{c[3]}", f"the item {c[3]}")}, of_batch)
    ran = leg_forms.Ran(1, {broken.unit_id(): {"exit": 1}, fine.unit_id(): {"exit": 0}, unread.unit_id(): {"exit": 3},
                            open_form.unit_id(): {"exit": 0}},
                        {f"h-{broken.unit_id()}.log": "FAIL\nerror[E0425]: cannot find value `row` in this scope\n"
                                                      "  --> crates/wz-capi-coop/src/pipeline.rs:4:9\n"})
    formed = forms_rows(red_lanes.closed(None, open_row), c[4], "d" * 40, asked, ran, dt.date(2026, 12, 19))
    frows = {r["lane"]: r for r in red_lanes.load(formed.text)[0]}
    opened_form = frows.get(broken.unit_id(), {})
    expect("a form that fails after its landing opens a row its item owns, and one that compiles closes its row",
           set(frows) == {broken.unit_id()} and opened_form.get("owner", "").startswith("the item 8ebb4494afa0")
           and opened_form.get("tip") == c[3] and opened_form.get("culprit") == "I" + "c" * 40
           and opened_form.get("note", "").startswith(broken.command() + FORMS_NOTE + "error[E0425]")
           and formed.closed == [open_form.unit_id()]
           and red_lanes.check(json.loads(formed.text), lanes) == [], (frows, formed.closed))
    expect("a form row's command is read back as its form",
           leg_forms.Form.of_command(opened_form.get("note", "").split(FORMS_NOTE, 1)[0]).unit_id() == broken.unit_id())
    expect("the item's message names what it opens and closes",
           forms_message(formed).splitlines()[0] == FORMS_SUBJECT and all(len(x.encode()) <= LINE_BYTES
                                                                       for x in forms_message(formed).splitlines()))
    unmeasured = forms_rows(red_lanes.closed(None, open_row), c[4], "d" * 40, {},
                            leg_forms.Ran(2, {open_form.unit_id(): {"exit": 3}}, {}), dt.date(2026, 12, 19))
    expect("an open form row the set did not measure stays", unmeasured.closed == [] and unmeasured.opened == [])

    states = [(r, life(r, order, seen.get(r["lane"], []), {"Z8": [c[3]]}.get(r["lane"], []))) for r in rows]
    counts = summary(states, {"Q1"})
    expect("the summary counts the open, the unowned and the recurred",
           counts["open"] == 2 and counts["unowned"] == 1 and counts["recurred"] == 1 and counts["claimed"] == 0
           and summary_line(counts).startswith("open 2 (unowned 1), claimed 0"), counts)
    expect("an owner is written to a unit's row, and a unit with none is refused",
           red_lanes.row_of(red_lanes.load(owned(got.text, "N1", "reds-1210"))[0], "N1").get("owner") == "reds-1210")
    try:
        owned(got.text, "Z9", "x")
        expect("an owner of a unit with no row is refused", False)
    except ValueError:
        expect("an owner of a unit with no row is refused", True)
    log = ("2026-12-10T01:00:00.1Z   L3 FAIL: a|src/lib.rs: failed: m::x\n"
           "2026-12-10T01:00:00.2Z test-sets failed: N1 L3 :: wz-x|src/lib.rs|m::x\n"
           "2026-12-10T01:00:00.3Z test-sets failed: N1 doc leg :: leaf|doc|src/lib.rs - f (line 3)\n"
           "2026-12-10T01:00:00.4Z test-sets failed: Q1 L9 :: other|src/lib.rs|y\n"
           "2026-12-10T01:00:00.5Z test-sets failed: N1 L3 :: wz-x|src/lib.rs|m::x\n")
    # Red when a test of another layer, or a malformed or repeated row, is read as this lane's.
    expect("a lane's failed tests are read from its legs' rows in a job log, once each",
           failed_tests(log, "N1") == ["wz-x|src/lib.rs|m::x", "leaf|doc|src/lib.rs - f (line 3)"]
           and failed_tests(log, "Z8") == [], failed_tests(log, "N1"))
    expect("the first failure annotation is read as its title and first line",
           first_failure([{"annotation_level": "warning", "message": "w"},
                          {"annotation_level": "failure", "title": "Layer A4", "message": "[A4-3] x\nmore"}])
           == "Layer A4: [A4-3] x" and first_failure([]) == "")

    import commit_verdict

    doc = {"jobs": {"test": {"name": "test", "steps": [{"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"}]},
                    "w": {"name": "w", "steps": [{"run": "true"}]}}}
    run = {"id": 55, "run_attempt": 1, "created_at": "2026-12-10T00:00:00Z", "head_sha": c[4], "event": "push",
           "display_title": "x", "status": "completed", "conclusion": "failure"}
    jobs = [{"id": 1001, "name": "test", "status": "completed", "conclusion": "success",
             "completed_at": "2026-12-10T01:00:00Z", "steps": [{"name": "Layer C1", "conclusion": "success"}]},
            {"id": 1002, "name": "w", "status": "completed", "conclusion": "failure",
             "completed_at": "2026-12-10T01:00:00Z", "steps": []}]
    obs = {o.unit: o for o in observations(commit_verdict.RunRead(run, "ci.yml", commit_verdict.PUSH, jobs, None, doc))}
    # Red when a lane step is not read as its lane's verdict, or a job unit as job:<id> with its job.
    expect("a run is read as its lanes' and its job units' verdicts at the commit it judged",
           obs.get("C1", Seen("", "", "", None, 0, 0, "", "", "")).verdict == PASS and obs["C1"].commit == c[4]
           and obs.get("job:w") is not None and obs["job:w"].verdict == FAIL and obs["job:w"].job_id == 1002
           and not obs["C1"].unjudged, obs)
    # A lane step cut while it ran is a fail with no verdict; a job unit cancelled is read as before,
    # since whether it started is not in what it says. Red if the cut step is no observation.
    cut_doc = {"jobs": {**doc["jobs"], "night": {"name": "night", "steps": [
        {"name": "Layer N1", "run": "bash scripts/run-ci.sh --layer N1"}]}}}
    cut_jobs = jobs + [{"id": 1003, "name": "night", "status": "completed", "conclusion": "cancelled",
                        "completed_at": "2026-12-10T02:00:00Z", "steps": [{"name": "Layer N1", "conclusion": "cancelled"}]}]
    cut_obs = {o.unit: o for o in observations(commit_verdict.RunRead(run, "ci.yml", commit_verdict.PUSH, cut_jobs,
                                                                      None, cut_doc))}
    expect("a lane step cut while it ran is read as a fail with no verdict",
           cut_obs.get("N1") is not None and cut_obs["N1"].verdict == FAIL and cut_obs["N1"].unjudged, cut_obs)

    with tempfile.TemporaryDirectory() as scratch:
        repo = Path(scratch)

        def g(*args: str) -> str:
            return git(repo, "-c", "user.name=fixture", "-c", "user.email=fixture@invalid",
                       "-c", "commit.gpgsign=false", *args).strip()

        def commit(files: dict[str, str], message: str) -> str:
            for name, body in files.items():
                (repo / name).parent.mkdir(parents=True, exist_ok=True)
                (repo / name).write_text(body, encoding="utf-8")
            g("add", "-A")
            g("commit", "-q", "-m", message)
            return g("rev-parse", "HEAD")

        g("init", "-q", "-b", "main")
        g("config", "user.name", "fixture")
        g("config", "user.email", "fixture@invalid")
        g("config", "commit.gpgsign", "false")
        first = commit({"a": "0", red_lanes.RED_LANES: red_lanes.closed(None, row)}, "base")
        direct = commit({"a": "1"}, "fix: a\n\n- b\n\nRepays: Z8\n")
        g("checkout", "-q", "-b", "side")
        commit({"b": "1"}, "fix: b\n\n- c\n\nRepays: job:w\n")
        g("checkout", "-q", "main")
        commit({"c": "1", red_lanes.RED_LANES: red_lanes.opened(red_lanes.closed(None, row), "Z8")}, "chore: c")
        g("merge", "-q", "--no-ff", "-m", "merge side", "side")
        landing = g("rev-parse", "HEAD")
        line = first_parents(repo, "HEAD", dt.date(2000, 1, 1))
        got_claims = claims_of(repo, line)
        # Red when a repay is placed at the commit that wrote it rather than the landing that brought it.
        expect("a repay is placed at the first-parent commit that landed it",
               got_claims == {"Z8": [direct], "job:w": [landing]} and line[0] == first and line[-1] == landing,
               (got_claims, line))
        history = file_history(repo, "HEAD", dt.date(2000, 1, 1))
        expect("the file's history is its units at each commit that changed it",
               [units for _, units in history] == [["Z8"], []], history)

        submitted: list[tuple[Path, str]] = []

        def submit(at: Path, commit: str) -> int:
            submitted.append((at, commit))
            return 0

        same = (repo / red_lanes.RED_LANES).read_text(encoding="utf-8")
        rc, why = land_change(repo, WRITES, SHERIFF_BRANCH, same, "x\n", submit)
        # Red when a reading that changes nothing lands an item, or a dirty checkout's change is
        # committed as the sheriff's.
        expect("a reading that changes no row lands nothing",
               rc == 0 and not submitted and g("rev-parse", "HEAD") == landing, why)
        (repo / "a").write_text("dirty", encoding="utf-8")
        rc, why = land_change(repo, WRITES, SHERIFF_BRANCH, text, "x\n", submit)
        expect("a checkout that is not clean lands nothing", rc == EXIT_USAGE and not submitted, why)
        g("checkout", "-q", "--", "a")
        message = land_message(same, got)
        rc, why = land_change(repo, WRITES, SHERIFF_BRANCH, got.text, message, submit)
        changed = g("show", "--name-only", "--format=", "HEAD").split()
        expect("a reading that changes rows is one commit of the file alone, on a branch named for its "
               "base, submitted once",
               rc == 0 and submitted == [(repo, g("rev-parse", "HEAD"))] and changed == [red_lanes.RED_LANES]
               and g("rev-parse", "HEAD^") == landing
               and g("rev-parse", "--abbrev-ref", "HEAD") == f"red-sheriff-{landing[:12]}"
               and (repo / red_lanes.RED_LANES).read_text(encoding="utf-8") == got.text
               and g("log", "-1", "--format=%B") == message.strip(), (why, changed))


    night_kinds = {"N1": ("Nightly",), "N2": ("CI night", "Nightly"), "P1": ("push", "Nightly"),
                   "H1": ("CI change", "Nightly"), "job:w": ("Platform night",)}
    tables = (["CI", "Nightly", "CI night", "Platform night"], {"CI change"}, "push")

    def asked(claimed, covered=()):
        return confirmation(claimed, night_kinds, *tables, order, list(covered))

    # Red when a unit only a night judges is not asked for, or one a push or change run judges is.
    one = asked([("N1", c[3])])
    expect("a repay of a unit only a night judges asks that night at its landing",
           one.sha == c[3] and one.titles == ["Nightly"], one)
    expect("a repay of a unit a push run or a change run judges asks nothing",
           asked([("P1", c[3]), ("H1", c[3])]).sha is None, asked([("P1", c[3]), ("H1", c[3])]))
    both = asked([("N2", c[2]), ("job:w", c[5]), ("N1", c[4])])
    # Red when two claims ask twice, or the ask is at an older landing than one it must hold.
    expect("claims of several nights are one ask at the newest landing, a night each, in the table's order",
           both.sha == c[5] and both.titles == ["Nightly", "Platform night"], both)
    expect("a night asked or in flight at the landing or later is not asked again; one at an older "
           "commit is", asked([("N1", c[3])], [("Nightly", c[4])]).sha is None
           and asked([("N1", c[3])], [("Nightly", c[2])]).titles == ["Nightly"]
           and asked([("N1", c[3])], [("CI night", c[6])]).titles == ["Nightly"])
    expect("a unit no run owes is said, and asks nothing",
           asked([("Q9", c[3])]).sha is None and "no run owes it" in asked([("Q9", c[3])]).lines[0])
    expect("a part's and a test case's kinds are their lane's",
           owing("N1:shard-0-of-2", night_kinds) == ("Nightly",)
           and owing("N1 :: p|src/lib.rs|t", night_kinds) == ("Nightly",))
    import commit_verdict as cv_owed

    expect("a lane is owed by every lane step's kinds, a job unit by its job's",
           kinds_by_unit([cv_owed.Owed("ci.yml", "test", "test", "Layer N1", "N1", ("push",)),
                          cv_owed.Owed("nightly.yml", "n", "n", "Layer N1", "N1", ("Nightly",)),
                          cv_owed.Owed("platform.yml", "w", "w", "", "", ("Platform night",))])
           == {"N1": ("push", "Nightly"), "job:w": ("Platform night",)})

    def refused() -> Sheriffed:
        raise Unread("gh: HTTP 401")

    unread_got, unread_said = sheriffed(text, refused, dt.date(2026, 12, 10))
    after = unread_got.text
    # Red when an unread reading changes a row, or leaves no reason.
    expect("an unread reading changes no row and says why in the file, keeping the day it began",
           red_lanes.load(after)[0] == red_lanes.load(text)[0]
           and (red_lanes.sheriff_of(after) or {}).get("unread", "").startswith("Unread: gh: HTTP 401")
           and (red_lanes.sheriff_of(after) or {}).get("since") == "2026-12-08"
           and "no row changed" in unread_said[0], (red_lanes.sheriff_of(after), unread_said))
    read_got, read_said = sheriffed(text, lambda: got, dt.date(2026, 12, 10))
    expect("a reading's file and lines are what the sheriff says",
           read_got.text == got.text and any(x.startswith("red-sheriff: opens N1") for x in read_said)
           and any(x.startswith("red-sheriff: closes Z8") for x in read_said), read_said)

    # Red when an unread reading whose only change is the wording of its reason lands an item, or
    # when keeping the note hides a row that changed.
    noted = red_lanes.with_sheriff(text, "gh: HTTP 502", "2026-12-09")
    reworded = red_lanes.with_sheriff(noted, "gh: HTTP 401", "2026-12-10")
    expect("a note whose words alone changed lands nothing, and rows that changed land",
           landed_text(noted, reworded) == noted
           and landed_text(noted, red_lanes.with_sheriff(got.text, "gh: HTTP 401", "2026-12-10"))
           != noted
           and landed_text(text, noted) == noted and landed_text(noted, got.text) == got.text,
           landed_text(noted, reworded))

    # Red when the item the queue took is misread, so the wait waits for another or none.
    expect("the submitted item is read from land.sh's own line",
           land_item("preflight ok\nLAND_ITEM=1503\n") == "1503" and land_item("refused\n") is None
           and land_item("x LAND_ITEM=9\n") is None, None)

    # Red when the item's message breaks COMMIT_FORMAT.md (a line over 72 bytes, more than three
    # bullets) or says other than the change.
    msg = land_message(text, got)
    lines = msg.splitlines()
    expect("the item's message says what it opens and closes, within the commit format",
           lines[0] == LAND_SUBJECT and lines[1] == "" and lines[2:] == ["- opens N1", "- closes Z8", "- the runs read again, so the note of the unread reading goes"]
           and all(len(x.encode()) <= LINE_BYTES for x in lines), lines)
    many = got._replace(opened=[{"lane": f"C1unit{i:02d}"} for i in range(30)], closed=[])
    expect("a long list of units is cut to a line and counted",
           all(len(x.encode()) <= LINE_BYTES for x in land_message(text, many).splitlines())
           and land_message(text, many).splitlines()[2].endswith("more"), land_message(text, many))
    unread_msg = land_message(red_lanes.with_sheriff(text, None, "2026-12-10"), unread_got).splitlines()
    expect("a reading that fails lands its note, and a reading after it lands the note's going",
           unread_msg[2:] == ["- the runs could not be read: Unread: gh: HTTP 401"]
           and land_message(after, got).splitlines()[-1].startswith("- the runs read again"), unread_msg)

    # Red when a red step of a lane parted by its legs is kept as one unit while its log names the
    # legs that failed: a part that turns red under a lane already red would open no row. Red too
    # when a log that does not name them whole, or names a leg no part holds, is read as a split.
    ledger_text = ("layer_c0_x() {\n    _runci_legs_open C0\n    _runci_leg a -- true\n"
                   "    _runci_leg a.check --after a -- true\n    _runci_leg b -- true\n"
                   "    _runci_leg c -- true\n    _runci_legs_close\n}\n")
    parts = {"a": ["a", "a.check"], "b": ["b"], "c": ["c"]}
    c0_fail = s(c[1], FAIL, unit="C0", run=5)
    split = by_parts(c0_fail, parts, ["a.check", "c"])
    expect("a red step of a parted lane is a verdict of each of its parts, red where a leg failed",
           [(x.unit, x.verdict, x.digest, x.job_id) for x in split]
           == [("C0:a", FAIL, red_d, 905), ("C0:b", PASS, red_d, 905), ("C0:c", FAIL, red_d, 905)], split)
    expect("a red step whose failed legs are not known whole stays the lane's",
           by_parts(c0_fail, parts, None) == [c0_fail] and by_parts(c0_fail, parts, []) == [c0_fail]
           and by_parts(c0_fail, parts, ["a", "nosuch"]) == [c0_fail] and by_parts(c0_fail, None, ["a"]) == [c0_fail])
    c0_pass = s(c[2], PASS, unit="C0", run=6)
    expect("a green step of a parted lane is a pass of the lane and of each part",
           [(x.unit, x.verdict) for x in by_parts(c0_pass, parts, None)]
           == [("C0", PASS), ("C0:a", PASS), ("C0:b", PASS), ("C0:c", PASS)])
    expect("each part a red step splits into keeps the legs of it that failed, and a passing one none",
           [x.legs for x in split] == [("a.check",), (), ("c",)], [x.legs for x in split])
    opened = sheriff(None, c, {"C0:a": [split[0]], "C0:b": [split[1]]}, {}, dt.date(2026, 12, 10),
                     lambda *_: False, {"C0"}, None, lambda o: {})
    part_rows = {r["lane"]: r for r in red_lanes.load(opened.text)[0]}
    expect("the sheriff opens a row of the red part alone, naming the legs it failed",
           sorted(part_rows) == ["C0:a"] and part_rows["C0:a"]["evidence"].get("legs") == ["a.check"], part_rows)
    asked: list[int] = []

    def log_of(job_id: int) -> str | None:
        asked.append(job_id)
        return "runci legs failed: C0 b\nrunci legs closed: C0 1\n"

    reader = part_reader(log_of, lambda rev, path: (
        f"{ledger_text}run_layer C0 layer_c0_x || overall=1\n"
        if path == "scripts/run-ci.sh" else None))
    got = reader(c0_fail) + reader(s(c[1], FAIL, unit="C0", run=5)) + reader(s(c[1], FAIL, unit="Z8"))
    expect("the reader splits a parted lane's red by the legs its job's log names, reading the log once",
           [(x.unit, x.verdict) for x in got]
           == [("C0:a", PASS), ("C0:b", FAIL), ("C0:c", PASS)] * 2 + [("Z8", FAIL)] and asked == [905],
           (got, asked))

    print(f"red-life selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="red_life.py", description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--sheriff", action="store_true")
    parser.add_argument("--confirm", action="store_true")
    parser.add_argument("--forms", action="store_true")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--land", action="store_true")
    parser.add_argument("--own")
    parser.add_argument("--owner")
    parser.add_argument("--repo")
    parser.add_argument("--days", type=int, default=DAYS)
    parser.add_argument("--json", action="store_true")
    try:
        args = parser.parse_args(argv)
    except SystemExit:
        return EXIT_USAGE
    today = dt.datetime.now(dt.timezone.utc).date()
    if args.selftest:
        return selftest()
    if args.own or args.owner:
        if not (args.own and args.owner):
            print("red-life: --own UNIT --owner NAME", file=sys.stderr)
            return EXIT_USAGE
        return cmd_own(ROOT, args.own, args.owner)
    if args.forms:
        if args.sheriff or args.confirm:
            print("red-life: --forms is a reading of its own", file=sys.stderr)
            return EXIT_USAGE
        return cmd_forms(ROOT, args.apply or args.land, args.land, today)
    if args.land and not args.sheriff:
        print("red-life: --land goes with --sheriff or --forms", file=sys.stderr)
        return EXIT_USAGE
    if args.sheriff:
        return cmd_sheriff(ROOT, args.repo, args.days, args.apply or args.land, today, args.land)
    if args.apply and not args.confirm:
        print("red-life: --apply goes with --sheriff or --confirm", file=sys.stderr)
        return EXIT_USAGE
    try:
        import commit_verdict

        repo = args.repo or commit_verdict.origin_repo(ROOT)
    except Exception as err:  # noqa: BLE001 -- commit_verdict.Refusal: named on stderr
        print(f"red-life: {err}", file=sys.stderr)
        return EXIT_USAGE
    if args.confirm:
        return cmd_confirm(ROOT, repo, args.days, args.apply, today)
    return cmd_read(ROOT, repo, args.days, args.json, today)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
