#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5034 (no register item) -- the verdict of one commit: every unit of every hosted workflow,
judged at that commit by a run, inherited by a run's plan from the run that passed it at the same
key, or named as not judged and why (docs/design/commit-verdicts.md).

    commit_verdict.py --sha SHA [--at REV] [--repo OWNER/NAME] [--workflow FILE ...] [--lane L ...]
    commit_verdict.py --check
    commit_verdict.py --selftest

## The units

A unit is what one verdict is kept for (`lane_verdicts.units`): a lane step (a step that runs
`bash scripts/run-ci.sh --layer <lane>`) of a job instance, or a job that runs no lane step. The
units a commit owes are those of the hosted workflows (`lane_verdicts.WORKFLOWS`) as `REV` (default
`SHA`) defines them, each owed by the runs whose jobs it is in: a push run of `ci.yml` for a job of
its push cadence, and each run of `scripts/lib/nights.json` (the nights, the change runs and the
candidate's run) whose `if` lets it run (`lane_verdicts.on_event`): a unit of a change-cadence lane
is owed by its workflow's change run and its night, one of a nightly lane by the night alone.

## The runs of a commit

For each workflow, every run whose head is `SHA` but one named for another commit, and every
dispatch named `<title> @ SHA` among the newest `DISPATCH_PAGES` pages of dispatches; of each, its
latest attempt's jobs and its `lane-plan` artifact. A run's jobs are read against the workflow file
it ran (the file at its head), so a candidate's run, dispatched on `main` at a later head, is read
by the file that named its jobs.

A kind of run (a push run, or a title of `nights.json`) no run of which ran at `SHA` (a newer
landing replaced its push run while it waited, or a night ran at another commit) is read from the
runs of that kind nearest it (`neighbour_runs`): first the one that judged its range, the oldest
after it was committed whose judged commit holds it, as `hosted_ranges.py` reads a push run's
range (`by: range`), then the newest before it (`by: earlier`). Such a run's verdict of a unit,
its own or one its plan reused, is this commit's only where the unit's fingerprint (`Prints`: its
lane digest, a job unit's tree, with its job's definition, env, runner label, actions and matrix
value, read from the clone as the plan keys it, each tree planned with its own parting) is the same
at both commits; it is then `inherited` with `by`, `range_run` and `range_head`, and otherwise
`moved`, no verdict. A unit the nearer run gave its verdict is not read from the farther one. An
opaque or class S lane has no fingerprint and is never inherited this way.

## The verdict of a unit

Every instance of a unit across those runs is an observation: a lane step's conclusion, a job
unit's job conclusion, or `reused` for a step or a job the run's plan skipped for a pass at the
same key (a skipped step is never read as `skipped` when the plan names it reused) (`lane_verdicts.py`, the plan), which is the verdict of the run that passed it there,
named as `inherited` ({run, commit, job}). The newest observation that judged (`success`,
`failure`, `timed_out`, `reused`) is the unit's verdict, `pass` or `fail`; when the ones that
judged disagree the unit is `flaky` there, and its verdict is `fail`, named by the newest red: a
pass after a fail at one commit is no pass (docs/design/red-lifecycle.md 8). A run whose plan
`lane_verdicts.py --sound` found against its rule (a `plan sound (<workflow>)` status of failure
naming the run, `unsound_runs`) is read as a run whose plan was not made: none of its reused
passes is inherited (docs/design/red-lifecycle.md 7). A unit with none is
`unjudged` with why: `in progress`, the newest instance's `cancelled`, `skipped` or `not run`,
`no job` (a run that owes it has no job of it), `moved` (a range's run judged it at a commit where
its inputs differ), `fingerprint unreadable: <why>` (whether they differ could not be read: one
unit's reading failing leaves every other unit as it is), or `no run` (no run that owes it judged
the commit).

## The answer

One JSON line, schema `SCHEMA`:

    {"schema", "sha", "at", "verdict": "green" | "red" | "partial",
     "runs": [{"id", "workflow", "title", "event", "attempt", "status", "conclusion",
               "created_at", "head_sha", "plan": "kept" | "unmade" | "none", "range": bool}],
     "units": [{"workflow", "job", "job_id", "step", "lane", "digest", "verdict", "conclusion",
                "run", "attempt", "inherited", "flaky", "why", "owed_by"}],
     "lanes": [lane, ...], "jobs": [job, ...],
     "reds": [{"lane", "job", "step", "conclusion", "run"}],
     "unjudged": [{"lane", "job", "step", "why", "owed_by"}],
     "culprit_of": [{"unit", "title", "state", "description", "created_at"}]}

`culprit_of` names the units the change runs' bisection (`hosted_ranges.py --culprits --change`)
found this commit the first red of, read from the commit's statuses.

`owed_by` names the kinds of run that owe the unit (`push`, or a title of `nights.json`): an
unjudged unit owed by a change run is waiting for one at this commit or a later commit with its key,
one owed by a night alone for the next night (docs/design/commit-verdicts.md, 3).

`job` is the name the run gives the job instance (a job no run has is named as written), `step` the
lane step's name ("" for a job unit), `lane` the lane the step dispatches ("" for a job unit).
`verdict` is red when a unit failed, partial when none failed and one is unjudged, else green.
`--lane` keeps only the units of those lanes, `--workflow` only those workflows' units and runs.
Exit 0 answered (whatever the verdict), 4 the runs could not be read, 2 a usage error or a
definition that cannot be read at `REV`; the reason on stderr.

`--check` holds this tree's definition to owing every unit: a unit of a hosted workflow that no run
of the push or of `nights.json` runs would be judged by no run at any commit (`unowed`).

`read_commit` is the same answer for a caller that imports this module; importing it reads and
writes nothing.
"""

from __future__ import annotations

import argparse
import io
import json
import re
import functools
import subprocess
import sys
import time
import zipfile
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_verdicts  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-commit-verdict/1"
WORKFLOW_DIR = ".github/workflows"
NIGHTS = "scripts/lib/nights.json"
#: The kind of a push run, beside the titles of the dispatched runs `nights.json` names.
PUSH = "push"
#: The artifact a run's plan keeps, and the file in it.
PLAN_ARTIFACT = "lane-plan"
PLAN_FILE = "lane-plan.json"
#: The pages of dispatched runs of each workflow read for the runs named for a commit, 100 a page.
DISPATCH_PAGES = 3
#: A run's name when it judges a commit it names (`night_dispatch.candidate_title`).
NAMED_SHA = re.compile(r" @ ([0-9a-f]{40})$")
JUDGED = ("success", "failure", "timed_out")
RED = ("failure", "timed_out")
REUSED = "reused"
#: A failure of `gh` worth asking again (`hosted_ranges.TRANSIENT`), and how often.
TRANSIENT = re.compile(r"\bHTTP (5[0-9][0-9]|429)\b")
GH_ATTEMPTS = 4
GH_FIRST_WAIT = 2.0
#: The flag a newer `gh api` prints a response holding terminal escape sequences with (a job's log
#: holds them: the runner colours it) and refuses that response without; an older `gh` knows no
#: such flag and refuses the flag instead.
GH_ESCAPES_FLAG = "--allow-escape-sequences"
ANSWERED, UNREADABLE, USAGE = 0, 4, 2
#: A job's name as written, which GitHub keeps for a job it skipped whole.
EXPRESSION = "${{"

Fetch = Callable[[str], bytes]
Show = Callable[[str, str], "str | None"]


class Refusal(Exception):
    """The question cannot be answered as asked: a usage error or a definition that cannot be read."""


class Unreadable(Exception):
    """The runs could not be read."""


class Owed(NamedTuple):
    """A unit as the commit's definition holds it: owed by the runs of `kinds`."""
    workflow: str
    job_id: str
    job: str
    step: str
    lane: str
    kinds: tuple[str, ...]


class RunRead(NamedTuple):
    """One run of a commit, read: its API record, its kind, its jobs, its plan, and the workflow
    file it ran."""
    run: dict
    workflow: str
    kind: str
    jobs: list[dict]
    plan: dict | None
    doc: dict
    #: For a push run that judged this commit inside its range (the commit's own push run was
    #: replaced while it waited, or it had none), the run's head: its verdicts are this commit's
    #: only for a unit whose inputs are the same here as there (`in_range`).
    head: str | None = None
    #: How it was found (`neighbour_runs`): `RANGE`, the run whose judged commit holds this one,
    #: or `EARLIER`, the newest before it.
    role: str = ""


#: A unit's fingerprint at a commit: its lane digest (a job unit's tree) with what its key holds of
#: its job's definition (`lane_verdicts.hosted_key`, but the image and the actions, which a run
#: names); None for a unit the commit does not define or that has no key there (opaque, class S,
#: unkeyed). Called as (commit, workflow, unit id).
Prints = Callable[[str, str, str], "str | None"]


class Seen(NamedTuple):
    when: str
    run: int
    attempt: int
    outcome: str
    inherited: dict | None
    digest: str | None


# -- the kinds of run ------------------------------------------------------------------------------


def kinds_of(text: str) -> dict[str, list[tuple[str, dict]]]:
    """For each workflow of `nights.json` (its text), the dispatched runs it names: (title, the
    context its jobs read)."""
    doc = json.loads(text)
    out: dict[str, list[tuple[str, dict]]] = {}
    for key in ("nights", "candidate", "change"):
        for entry in doc.get(key) or []:
            ctx = {"event": "workflow_dispatch", "inputs": {str(k): str(v) for k, v in (entry.get("inputs") or {}).items()}}
            out.setdefault(str(entry["workflow"]), []).append((str(entry["title"]), ctx))
    return out


def contexts_of(workflow: str, doc: dict, dispatched: dict[str, list[tuple[str, dict]]]) -> list[tuple[str, dict]]:
    """The kinds of run of a workflow, each with the context its jobs read: a push run when a push
    starts it, and each dispatched run the table names."""
    out: list[tuple[str, dict]] = []
    if "push" in lane_verdicts._triggers_of(doc):
        out.append((PUSH, {"event": "push", "inputs": {}}))
    out += dispatched.get(workflow, [])
    return out


def kind_of_run(run: dict, kinds: list[tuple[str, dict]]) -> str | None:
    """The kind of a run: a push run, or the dispatched run its name's title names."""
    if run.get("event") == "push":
        return PUSH
    title = NAMED_SHA.sub("", str(run.get("display_title") or run.get("name") or ""))
    return next((k for k, _ in kinds if k == title), None)


def owed(workflow: str, doc: dict, kinds: list[tuple[str, dict]]) -> list[Owed]:
    """The units of a workflow as `doc` defines them, each with the kinds of run that owe it."""
    jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
    out: list[Owed] = []
    seen: set[tuple[str, str]] = set()
    for unit in lane_verdicts.units(workflow, doc):
        by = tuple(k for k, ctx in kinds if lane_verdicts.on_event(jobs.get(unit.job) or {}, ctx))
        template = str(jobs[unit.job].get("name") or unit.job)
        step = _template_step(jobs[unit.job], unit.lane) if unit.lane else ""
        if not by or (unit.job, step) in seen:
            continue
        seen.add((unit.job, step))
        out.append(Owed(workflow, unit.job, template, step, unit.lane, by))
    return out


def unowed(workflow: str, doc: dict, kinds: list[tuple[str, dict]]) -> list[str]:
    """Each unit of a workflow that no kind of run owes, as a finding."""
    jobs = {str(k): v or {} for k, v in (doc.get("jobs") or {}).items()}
    out: list[str] = []
    for unit in lane_verdicts.units(workflow, doc):
        if not any(lane_verdicts.on_event(jobs.get(unit.job) or {}, ctx) for _, ctx in kinds):
            what = f"lane {unit.lane}" if unit.lane else "its job"
            out.append(f"UNOWED {workflow} [{unit.job}]: {what} runs on no run of the push or of {NIGHTS}, so no "
                       "run judges it at any commit")
    return list(dict.fromkeys(out))


def check(root: Path = ROOT) -> int:
    dispatched = kinds_of((root / NIGHTS).read_text())
    found: list[str] = []
    counted = 0
    for wf in lane_verdicts.WORKFLOWS:
        doc = workflow_doc((root / WORKFLOW_DIR / wf).read_text())
        kinds = contexts_of(wf, doc, dispatched)
        found += unowed(wf, doc, kinds)
        counted += len(owed(wf, doc, kinds))
    for line in found:
        print(line)
    print(f"commit-verdict: {counted} unit(s) of {len(lane_verdicts.WORKFLOWS)} workflow(s) owed by a run, "
          f"{len(found)} owed by none")
    return 1 if found else 0


def _template_step(job: dict, lane: str) -> str:
    for step in job.get("steps") or []:
        if lane_verdicts.lane_of(step.get("run")) == lane:
            return str(step.get("name") or "")
    return ""


def name_regex(template: str) -> re.Pattern[str]:
    """The names a run gives the instances of a step or a job named `template`: each expression in
    it any text, and GitHub's `(<value>, ...)` after a matrix job's name."""
    parts = re.split(r"\$\{\{.*?\}\}", template)
    return re.compile("^" + ".+?".join(re.escape(p) for p in parts) + r"(?: \(.+\))?$", re.S)


# -- the observations of the runs -------------------------------------------------------------------


def _step_outcome(job: dict, pattern: re.Pattern[str]) -> tuple[str, str]:
    """(the step's name in the run, what a finished job instance says of the lane step). A step the
    plan reused reads as skipped here; `observe` puts the plan's pass in its place."""
    for s in job.get("steps") or []:
        name = str(s.get("name") or "")
        if not pattern.match(name):
            continue
        got = s.get("conclusion")
        if got in JUDGED:
            return name, str(got)
        return name, "cancelled" if got == "cancelled" else "skipped" if got == "skipped" else "not run"
    return "", "cancelled" if job.get("conclusion") == "cancelled" else "not run"


def _job_outcome(job: dict) -> str:
    got = job.get("conclusion")
    if got in JUDGED:
        return str(got)
    return "cancelled" if got == "cancelled" else "skipped" if got == "skipped" else "not run"


Row = tuple[str, str, str]


def observe(read: RunRead, differs: Callable[[str], str] | None = None, lanes: Iterable[str] | None = None
            ) -> tuple[dict[Row, list[Seen]], dict[Row, tuple[str, str]]]:
    """What one run says of each unit instance: its observations by (workflow, job name, step
    name), and each instance's (job id, lane). A run read for its range (`read.head`) says it
    only of the units `differs` finds unmoved between this commit and its head (`in_range`).
    With `lanes`, only of the units of those lanes: no other unit's fingerprint is made."""
    wanted = set(lanes) if lanes is not None else None
    run = read.run
    run_id = int(run["id"])
    attempt = int(run.get("run_attempt") or 1)
    plan = read.plan if read.plan and not read.plan.get("failed") else None
    plan_units = list((plan or {}).get("units") or [])
    reused_units = {(str(u.get("job_name")), str(u.get("name") or "")): u for u in plan_units if u.get("reused")}
    digests = {(str(u.get("job_name")), str(u.get("name") or "")): u.get("digest") for u in plan_units}
    jobs_doc = {str(k): v or {} for k, v in (read.doc.get("jobs") or {}).items()}
    lanes_of = {j: [(str(s.get("name") or ""), str(lane_verdicts.lane_of(s.get("run"))))
                    for s in (v.get("steps") or []) if lane_verdicts.lane_of(s.get("run"))]
                for j, v in jobs_doc.items()}
    name_of = lane_verdicts.name_reader(read.doc)
    obs: dict[Row, list[Seen]] = {}
    ids: dict[Row, tuple[str, str]] = {}

    def add(job_name: str, job_id: str, step: str, lane: str, seen: Seen) -> None:
        if wanted is not None and lane not in wanted:
            return
        row = (read.workflow, job_name, step)
        obs.setdefault(row, []).append(seen)
        ids[row] = (job_id, lane)

    for job in read.jobs:
        name = str(job.get("name") or "")
        job_id = name_of(name)
        if job_id is None or job_id == lane_verdicts.PLAN_JOB or job_id not in jobs_doc:
            continue
        when = str(job.get("completed_at") or job.get("started_at") or run.get("created_at") or "")
        done = job.get("status") == "completed"
        steps = lanes_of.get(job_id) or []
        if not steps:
            outcome = _job_outcome(job) if done else "in progress"
            add(name, job_id, "", "", Seen(when, run_id, attempt, outcome, None, digests.get((name, ""))))
            continue
        for template, lane in steps:
            if done:
                step, outcome = _step_outcome(job, name_regex(template))
            else:
                step, outcome = "", "in progress"
            step = step or template
            add(name, job_id, step, lane, Seen(when, run_id, attempt, outcome, None, digests.get((name, step))))
    # A step the plan reused is skipped in its job, a reused instance of a matrix the plan writes has
    # no job in the run, and a job the plan skipped whole is listed under its name as written: the
    # plan says what each reused, and that pass takes the place of the skip.
    for (job_name, step), u in reused_units.items():
        row = (read.workflow, job_name, step)
        if any(s.outcome in JUDGED + (REUSED,) for s in obs.get(row, [])):
            continue
        obs[row] = [s for s in obs.get(row, []) if s.outcome != "skipped"]
        add(job_name, str(u.get("job") or ""), step, str(u.get("lane") or ""),
            Seen(str(run.get("created_at") or ""), run_id, attempt, REUSED, _inherited(u, job_name), u.get("digest")))
    if read.head is not None:
        obs = in_range(obs, ids, unit_ids_of(read), read.head, run_id, differs or (lambda _uid: UNREAD),
                       read.role or RANGE)
    return obs, ids


def unit_ids_of(read: RunRead) -> dict[tuple[str, str], str]:
    """Each unit instance of a run by (the job name the run gives it, the step's name): the plan's
    id, or for a run with no plan kept, the id of the unit its file defines under that name (a matrix
    shard's id holds its value)."""
    plan = read.plan if read.plan and not read.plan.get("failed") else None
    unit_ids = {(u.job_name, u.name): u.id for u in lane_verdicts.units(read.workflow, read.doc)}
    unit_ids.update({(str(u.get("job_name")), str(u.get("name") or "")): str(u.get("id"))
                     for u in (plan or {}).get("units") or [] if u.get("id")})
    return unit_ids


def uid_of(row: Row, ids: dict[Row, tuple[str, str]], unit_ids: dict[tuple[str, str], str]) -> str:
    """A row's unit id (`unit_ids_of`), else `<job>/<lane>` (`<job>` for a job unit), which a matrix
    instance never matches, so it is not inherited."""
    job_id, lane = ids[row]
    return unit_ids.get((row[1], row[2])) or (f"{job_id}/{lane}" if lane else job_id)


def judged_rows(read: RunRead, lanes: Iterable[str] | None = None) -> dict[Row, tuple[str, str]]:
    """The unit instances a run judged (a verdict, or a pass its plan reused), as `observe` reads
    them at the run's own commit, each with its (job id, lane); with `lanes`, of those lanes."""
    seen, ids = observe(read._replace(head=None), lanes=lanes)
    return {row: ids[row] for row, got in seen.items() if any(s.outcome in JUDGED + (REUSED,) for s in got)}


#: How a run judging another commit was found (`neighbour_runs`).
RANGE, EARLIER = "range", "earlier"
#: The most runs of a kind read on each side of a commit (`neighbour_runs`): runs whose plans were
#: not made are read past, to this many.
NEAR_RUNS = 4
#: Why a unit a range's run judged is not this commit's: its inputs moved between here and there.
MOVED = "moved"
#: Why a run read later for its neighbourhood says nothing of a unit an earlier one gave it.
NEARER = "judged by a nearer run"
#: Why it is not either: its fingerprint could not be read at one of the two commits, so whether
#: its inputs moved is not known (followed by what refused it).
UNREAD = "fingerprint unreadable"


def in_range(obs: dict[Row, list[Seen]], ids: dict[Row, tuple[str, str]], unit_ids: dict[tuple[str, str], str],
             head: str, run_id: int, differs: Callable[[str], str], by: str = RANGE) -> dict[Row, list[Seen]]:
    """The observations of a run that judged this commit inside its range, at `head`: a unit's
    verdict there is its verdict here when its fingerprint is the same at both commits (its lane
    digest and its job's definition: the key it would have here; `differs` says "" then), named as
    inherited from that run and head (`by: range`); otherwise no verdict, with why `differs`
    gives: `MOVED`, or `UNREAD` and what refused the reading of one unit, which leaves every other
    unit as it is. The unit's id is the plan's, or,
    for a run with no plan, `<job>/<lane>` (`<job>` for a job unit), which a matrix instance never
    matches, so it is not inherited."""
    out: dict[Row, list[Seen]] = {}
    uid_of = {row: unit_ids.get((row[1], row[2])) or (f"{ids[row][0]}/{ids[row][1]}" if ids[row][1] else ids[row][0])
              for row in obs}
    warm = getattr(differs, "warm", None)
    if warm is not None:
        warm([uid_of[row] for row, seen in obs.items() if any(s.outcome in JUDGED + (REUSED,) for s in seen)])
    for row, seen in obs.items():
        uid = uid_of[row]
        # A unit the run did not judge has nothing to inherit, and its fingerprint is not read.
        why = differs(uid) if any(s.outcome in JUDGED + (REUSED,) for s in seen) else MOVED
        if why == NEARER:
            # A farther run says nothing of a unit a nearer one answered for.
            continue
        moved = []
        for s in seen:
            if s.outcome not in JUDGED + (REUSED,):
                moved.append(s)
            elif not why:
                held = dict(s.inherited or {"run": run_id, "commit": head, "job": row[1]})
                moved.append(s._replace(inherited={**held, "by": by, "range_run": run_id, "range_head": head}))
            else:
                moved.append(s._replace(outcome=why))
        out[row] = moved
    return out


def _inherited(unit: dict | None, job_name: str) -> dict | None:
    if not unit or not unit.get("reused"):
        return None
    held = unit["reused"]
    return {"run": held.get("run"), "commit": held.get("commit"), "job": held.get("job") or job_name}


def fold(seen: list[Seen]) -> dict:
    """A unit's verdict from its observations (module docstring)."""
    judged = sorted((s for s in seen if s.outcome in JUDGED + (REUSED,)), key=lambda s: (s.when, s.run), reverse=True)
    if judged:
        # A pass after a fail at one commit is a flake, and a flake is a fail: a retry never makes
        # a red green (docs/design/red-lifecycle.md 8). The newest red names it.
        reds = [s for s in judged if s.outcome in RED]
        top = reds[0] if reds else judged[0]
        passes = {s.outcome not in RED for s in judged}
        return {"verdict": "fail" if top.outcome in RED else "pass", "conclusion": top.outcome, "run": top.run,
                "attempt": top.attempt, "inherited": top.inherited, "flaky": len(passes) > 1, "why": "",
                "digest": top.digest}
    # Of the observations that judged nothing, the one that says most of this commit names why: a run
    # in progress, then a neighbour's unit whose inputs moved or could not be read, then the newest.
    def telling(s: Seen) -> tuple:
        return (s.outcome == "in progress", s.outcome == MOVED or s.outcome.startswith(UNREAD), s.when, s.run)
    newest = max(seen, key=telling)
    why = newest.outcome
    return {"verdict": "unjudged", "conclusion": why, "run": newest.run, "attempt": newest.attempt,
            "inherited": None, "flaky": False, "why": why, "digest": newest.digest}


def table(sha: str, at: str, expected: list[Owed], runs: list[RunRead], prints: Prints | None = None,
          lanes: Iterable[str] | None = None) -> dict:
    """The answer (module docstring) from the units `at` defines and the runs read of `sha`;
    `prints` reads a unit's fingerprint at a commit for a run read for its range. With `lanes`,
    the answer of those lanes' units alone, for which only their fingerprints are made."""
    lanes = list(lanes) if lanes is not None else None
    expected = [o for o in expected if lanes is None or o.lane in lanes]
    obs: dict[Row, list[Seen]] = {}
    ids: dict[Row, tuple[str, str]] = {}
    given: set[tuple[str, str]] = set()
    asked: set[tuple[str, str, str]] = set()
    for read in runs:
        differs = None
        if read.head is not None and prints is not None:
            def nearer(uid: str, wf: str, role: str) -> bool:
                # A unit a nearer run gave its verdict asks no farther one, and one whose inputs
                # moved between this commit and the nearer run on a side asks no farther run on
                # that side, whose commit is farther still: reading a fingerprint is the cost.
                return (wf, uid) in given or (wf, role, uid) in asked

            def differs(uid: str, wf: str = read.workflow, head: str = read.head, role: str = read.role) -> str:
                if nearer(uid, wf, role):
                    return NEARER
                asked.add((wf, role, uid))
                # One unit's reading failing leaves it unjudged and every other unit as it is: an
                # old tree is read by this code, which it may refuse.
                try:
                    here = prints(sha, wf, uid)
                    there = prints(head, wf, uid) if here is not None else None
                except FingerprintError as err:
                    return f"{UNREAD}: {err}"
                except Exception as err:  # noqa: BLE001 -- named in the unit's why
                    return f"{UNREAD}: {type(err).__name__}: {err}"
                if here is not None and here == there:
                    given.add((wf, uid))
                    return ""
                return MOVED

            if hasattr(prints, "warm"):
                # The lanes of every unit this run judged are analysed at once at both commits;
                # a failure there is left to the unit that asks, which names it.
                def warm(uids: list[str], wf: str = read.workflow, head: str = read.head, role: str = read.role) -> None:
                    left = [u for u in uids if not nearer(u, wf, role)]
                    for commit in (sha, head):
                        try:
                            prints.warm(commit, wf, left)
                        except Exception:  # noqa: BLE001 -- asked again unit by unit
                            pass
                differs.warm = warm
        o, i = observe(read, differs, lanes)
        for row, seen in o.items():
            obs.setdefault(row, []).extend(seen)
        ids.update(i)
    units: list[dict] = []
    matched: set[Row] = set()
    have = {(r.workflow, r.kind) for r in runs}
    for want in expected:
        job_re = name_regex(want.job)
        step_re = name_regex(want.step) if want.step else None
        rows = [row for row in obs if row[0] == want.workflow and ids[row][0] == want.job_id
                and job_re.match(row[1]) and (step_re.match(row[2]) if step_re else row[2] == "")]
        # A job skipped whole is listed under its name as written; its instances, when any, say more.
        if len(rows) > 1:
            rows = [r for r in rows if EXPRESSION not in r[1]] or rows
        if not rows:
            why = "no job" if any((want.workflow, k) in have for k in want.kinds) else "no run"
            units.append({"workflow": want.workflow, "job": want.job, "job_id": want.job_id, "step": want.step,
                          "lane": want.lane, "digest": None, "verdict": "unjudged", "conclusion": why, "run": None,
                          "attempt": None, "inherited": None, "flaky": False, "why": why,
                          "owed_by": list(want.kinds)})
            continue
        for row in sorted(rows):
            matched.add(row)
            units.append({"workflow": row[0], "job": row[1], "job_id": want.job_id, "step": row[2],
                          "lane": want.lane, **fold(obs[row]), "owed_by": list(want.kinds)})
    # A unit a run judged that `at` does not define (a run of a later file) is still the commit's.
    for row in sorted(set(obs) - matched):
        job_id, lane = ids[row]
        units.append({"workflow": row[0], "job": row[1], "job_id": job_id, "step": row[2], "lane": lane,
                      **fold(obs[row]), "owed_by": []})
    units.sort(key=lambda u: (u["workflow"], u["job"], u["step"]))
    return lists({"schema": SCHEMA, "sha": sha, "at": at, "runs": [run_doc(r) for r in runs], "units": units})


def lists(answer: dict) -> dict:
    """The answer with the lists its units give made: lanes, jobs, reds, unjudged and the verdict."""
    units = answer["units"]
    reds = [{"lane": u["lane"], "job": u["job"], "step": u["step"], "conclusion": u["conclusion"], "run": u["run"]}
            for u in units if u["verdict"] == "fail"]
    unjudged = [{"lane": u["lane"], "job": u["job"], "step": u["step"], "why": u["why"],
                 "owed_by": u.get("owed_by", [])} for u in units if u["verdict"] == "unjudged"]
    return {**answer, "lanes": sorted({u["lane"] for u in units if u["lane"]}),
            "jobs": sorted({u["job"] for u in units}), "reds": reds, "unjudged": unjudged,
            "verdict": "red" if reds else "partial" if unjudged else "green"}


def run_doc(read: RunRead) -> dict:
    run = read.run
    plan = "none" if read.plan is None else "unmade" if read.plan.get("failed") or \
        read.plan.get("schema") == lane_verdicts.UNMADE_SCHEMA else "kept"
    return {"id": int(run["id"]), "workflow": read.workflow, "title": read.kind, "event": run.get("event"),
            "attempt": int(run.get("run_attempt") or 1), "status": run.get("status"),
            "conclusion": run.get("conclusion"), "created_at": run.get("created_at"), "head_sha": run.get("head_sha"),
            "plan": plan, "range": read.head is not None}


def only(answer: dict, workflows: list[str] | None, lanes: list[str] | None) -> dict:
    """The answer narrowed to the units of `workflows` and `lanes`, its lists made again."""
    units = [u for u in answer["units"] if (not workflows or u["workflow"] in workflows)
             and (not lanes or u["lane"] in lanes)]
    runs = [r for r in answer["runs"] if not workflows or r["workflow"] in workflows]
    return lists({**answer, "runs": runs, "units": units})


# -- reading ---------------------------------------------------------------------------------------


def gh_api_flags(run: Callable[..., subprocess.CompletedProcess] = subprocess.run) -> tuple[str, ...]:
    """The flags this machine's `gh api` is asked with: `GH_ESCAPES_FLAG` where it knows the flag.
    The probe asks for the help with the flag, which sends no request: a `gh` that knows the flag
    prints its help, one that does not refuses the flag before it reads `--help`."""
    done = run(["gh", "api", GH_ESCAPES_FLAG, "--help"], capture_output=True)
    return (GH_ESCAPES_FLAG,) if done.returncode == 0 else ()


@functools.lru_cache(maxsize=1)
def _probed_api_flags() -> tuple[str, ...]:
    """`gh_api_flags` of this machine's `gh`, probed once a process."""
    return gh_api_flags()


def gh_fetch(path: str, run: Callable[..., subprocess.CompletedProcess] = subprocess.run,
             sleep: Callable[[float], None] = time.sleep,
             flags: Callable[[], tuple[str, ...]] = _probed_api_flags) -> bytes:
    """`gh api <path>`'s output, asked with `flags()` (`gh_api_flags`), so a job's log is read by
    an older `gh` and a newer one alike; a transient failure (`TRANSIENT`) is asked again after a
    wait that doubles, `GH_ATTEMPTS` asks in all."""
    wait = GH_FIRST_WAIT
    for attempt in range(1, GH_ATTEMPTS + 1):
        done = run(["gh", "api", *flags(), path], capture_output=True)
        if done.returncode == 0:
            return done.stdout
        said = done.stderr.decode("utf-8", "replace").strip()
        if not TRANSIENT.search(said) or attempt == GH_ATTEMPTS:
            raise Unreadable(f"gh api {path}: {said.splitlines()[-1] if said else f'exit {done.returncode}'}")
        sleep(wait)
        wait *= 2
    raise AssertionError("unreachable: the last ask returns or raises")


#: What GitHub answers of a log it holds no more, or never held (a job cancelled before a step).
LOG_GONE = re.compile(r"\bHTTP (404|410)\b")


def job_log(repo: str, job_id: int, fetch: Fetch = gh_fetch) -> str | None:
    """A job's log, None where GitHub keeps none. Any other failure raises `Unreadable`: a caller
    that took it for no log would say nothing of the job, as a job that said nothing does."""
    try:
        return fetch(f"repos/{repo}/actions/jobs/{job_id}/logs").decode("utf-8", "replace")
    except Unreadable as why:
        if LOG_GONE.search(str(why)):
            return None
        raise


def _json(fetch: Fetch, path: str) -> dict:
    try:
        return json.loads(fetch(path))
    except ValueError as err:
        raise Unreadable(f"{path}: {err}") from err


def read_runs(fetch: Fetch, repo: str, sha: str, workflow: str) -> list[dict]:
    """The runs of `workflow` that judge `sha` (module docstring), newest first, each once."""
    base = f"repos/{repo}/actions/workflows/{workflow}/runs"
    found: dict[int, dict] = {}
    try:
        for run in _json(fetch, f"{base}?head_sha={sha}&per_page=100")["workflow_runs"]:
            named = NAMED_SHA.search(str(run.get("display_title") or ""))
            if named is None or named.group(1) == sha:
                found[int(run["id"])] = run
        for page in range(1, DISPATCH_PAGES + 1):
            runs = _json(fetch, f"{base}?event=workflow_dispatch&per_page=100&page={page}")["workflow_runs"]
            for run in runs:
                named = NAMED_SHA.search(str(run.get("display_title") or ""))
                if named is not None and named.group(1) == sha:
                    found[int(run["id"])] = run
            if len(runs) < 100:
                break
    except (KeyError, TypeError) as err:
        raise Unreadable(f"the runs of {workflow} at {sha}: {err}") from err
    return sorted(found.values(), key=lambda r: (str(r.get("created_at") or ""), int(r["id"])), reverse=True)


def _ran(fetch: Fetch, repo: str, run: dict) -> bool:
    """Whether a run ran (`hosted_ranges.ran`): every run but one that ended cancelled with no job,
    a pending run a newer one replaced in its group."""
    if run.get("conclusion") != "cancelled":
        return True
    try:
        return int(_json(fetch, f"repos/{repo}/actions/runs/{int(run['id'])}/jobs?per_page=1")["total_count"]) > 0
    except (KeyError, TypeError, ValueError) as err:
        raise Unreadable(f"whether run {run['id']} ran: {err}") from err


def _contains(fetch: Fetch, repo: str, head: str, sha: str) -> bool:
    """Whether `head` is `sha` or has it in its history (the compare API's base...head)."""
    if head == sha:
        return True
    try:
        return _json(fetch, f"repos/{repo}/compare/{sha}...{head}").get("status") in ("ahead", "identical")
    except (Unreadable, AttributeError):
        return False


def judged_commit(run: dict) -> str:
    """The commit a run judged: the one its name gives (`<title> @ <sha>`), else its head."""
    named = NAMED_SHA.search(str(run.get("display_title") or ""))
    return named.group(1) if named else str(run.get("head_sha") or "")


def _runs_of_kind(fetch: Fetch, repo: str, workflow: str, kind: str, kinds: list[tuple[str, dict]],
                  since: str) -> list[dict]:
    """The runs of `workflow` of `kind`, newest first, read back to the first one that ran
    before `since` (or `DISPATCH_PAGES` pages): push runs of main, or the dispatches whose name's
    title is `kind`."""
    if kind == PUSH:
        base = f"repos/{repo}/actions/workflows/{workflow}/runs?branch=main&event=push&per_page=100"
    else:
        base = f"repos/{repo}/actions/workflows/{workflow}/runs?event=workflow_dispatch&per_page=100"
    out: list[dict] = []
    try:
        for page in range(1, DISPATCH_PAGES + 1):
            runs = _json(fetch, f"{base}&page={page}")["workflow_runs"]
            out += [r for r in runs if kind_of_run(r, kinds) == kind]
            if len(runs) < 100 or any(str(r.get("created_at") or "") < since and r.get("conclusion") != "cancelled"
                                      for r in out):
                break
    except (KeyError, TypeError) as err:
        raise Unreadable(f"the {kind} runs of {workflow}: {err}") from err
    return out


def first_pages(repo: str, sha: str, workflow: str) -> list[str]:
    """The lists of runs every reading of `sha` asks of `workflow` (`read_runs`, `_runs_of_kind`)."""
    base = f"repos/{repo}/actions/workflows/{workflow}/runs"
    return [f"{base}?head_sha={sha}&per_page=100", f"{base}?event=workflow_dispatch&per_page=100&page=1",
            f"{base}?branch=main&event=push&per_page=100&page=1"]


#: How many paths `prefetch` asks at once.
PREFETCH_WORKERS = 8


def prefetch(fetch: Fetch, paths: list[str]) -> None:
    """Asks `paths` side by side, for a `KeptFetch` to hold: each ask is a process of its own
    that waits on the network. One that fails is asked again where it is read, and fails there."""
    import concurrent.futures

    def ask(path: str) -> None:
        try:
            fetch(path)
        except Exception:  # noqa: BLE001 -- asked again where it is read
            pass
    with concurrent.futures.ThreadPoolExecutor(max_workers=PREFETCH_WORKERS) as pool:
        list(pool.map(ask, paths))


def neighbour_runs(fetch: Fetch, repo: str, sha: str, workflow: str, kind: str, kinds: list[tuple[str, dict]],
                   own: list[dict], covers: Callable[[dict], set], planned: Callable[[dict], bool],
                   owes: set) -> list[tuple[str, dict]]:
    """The runs of `kind` that judged a commit near `sha`, read when no run of that kind at `sha`
    ran: first the run that judged `sha`'s range (the oldest, after `sha` was committed, that ran
    and whose judged commit holds `sha`, as hosted_ranges.py reads a push run's range; one that holds
    it is followed only by ones that do, so it is found by halving), then the newest that ran before.
    Their verdicts are `sha`'s only by fingerprint (`in_range`): the order is which run is asked
    first, not what makes a verdict this commit's. Each side gives runs nearest first, each one that
    judged a unit the nearer ones did not (`covers`: a run whose plan was not made judged only the
    jobs it ran whole, and every lane step skipped), until the units the kind owes (`owes`, by
    job and lane) are judged, a run whose plan was made (`planned`) is read, or `NEAR_RUNS`. A
    kind whose own run at `sha` judged no unit is read from its neighbours as one that has none."""
    if any(kind_of_run(r, kinds) == kind and _ran(fetch, repo, r) and covers(r) for r in own):
        return []
    try:
        since = str(_json(fetch, f"repos/{repo}/commits/{sha}")["commit"]["committer"]["date"])
    except (Unreadable, KeyError, TypeError):
        since = min((str(r.get("created_at") or "") for r in own), default="")
    runs = [r for r in _runs_of_kind(fetch, repo, workflow, kind, kinds, since)
            if judged_commit(r) != sha and r.get("status") == "completed"]
    ordered = sorted(runs, key=lambda r: (str(r.get("created_at") or ""), int(r["id"])))
    later = [r for r in ordered if str(r.get("created_at") or "") >= since]
    earlier = [r for r in ordered if str(r.get("created_at") or "") < since]
    lo, hi = 0, len(later)
    while lo < hi:
        mid = (lo + hi) // 2
        if _contains(fetch, repo, judged_commit(later[mid]), sha):
            hi = mid
        else:
            lo = mid + 1
    # Holding `sha` is monotone over every run, so the halving is over all of them; of those that
    # hold it, the first that judged a unit is the range's run.
    def side(candidates: list[dict]) -> list[dict]:
        out: list[dict] = []
        covered: set = set()
        for r in candidates:
            if len(out) == NEAR_RUNS or owes <= covered:
                break
            got = covers(r) if _ran(fetch, repo, r) else set()
            if got - covered:
                out.append(r)
                covered |= got
                if planned(r):
                    break
        return out
    return [(RANGE, r) for r in side(later[lo:])] + [(EARLIER, r) for r in side(list(reversed(earlier)))]


#: Where the fingerprints of each commit's units are kept between runs (`plan_store.py`): one record
#: per commit, workflow and unit under the version of the code that reads them
#: (`LocalPrints.version`), so two readings that made other units write other records.
PRINTS_STORE = "commit-verdict/prints"
#: The key of a kept refusal to read a fingerprint, in place of the fingerprint.
ERROR = "error"


class FingerprintError(Exception):
    """A unit's fingerprint cannot be read at a commit; its text names the failure as first met."""


class LocalPrints:
    """`Prints` read from the clone at `root`, as the plan keys a unit (`lane_verdicts.keyer`):
    the lane digest of the units its step runs, or the tree's for a job unit, with the unit's job
    definition, env, runner label, actions and matrix value. Both commits are trees compared, not
    judged (`lane_digest.lanes`, `judged=False`): each is planned with its own script's parting,
    so a tree whose parting this code would refuse is still read, and a lane parted at one commit
    and whole at the other has other units there, so another fingerprint.

    A fingerprint is a function of the commit and of this reading code alone, so each is kept in
    the plan store and read back by a later reading of the same commit; `warm` analyses the lanes
    of every unit a run is about to ask of in one plan of the tree, side by side
    (`lane_digest.analyse_all`), where asking one lane at a time plans the tree for each."""

    def __init__(self, root: Path, show: Show, store: Path | None | bool = True) -> None:
        import plan_store

        self.root, self.show = root, show
        self.dir = plan_store.store(PRINTS_STORE, checkout=root) if store is True else (store or None)
        self.read_at: dict[tuple[str, str], tuple[object, dict] | None] = {}
        self.lanes_at: dict[tuple[str, str], dict[str, dict]] = {}
        self.kept: dict[tuple[str, str], dict[str, str | dict | None]] = {}
        self.new: set[tuple[str, str, str]] = set()
        self._version: str | None = None

    def version(self) -> str:
        """The lane reader's version (`lane_digest._reader_version`) with this file's and
        lane_verdicts.py's text: what reads a fingerprint."""
        if self._version is None:
            import hashlib

            import lane_digest

            mine = hashlib.sha256()
            mine.update(lane_digest._reader_version().encode())
            for path in (Path(__file__), Path(lane_verdicts.__file__)):
                mine.update(path.read_bytes())
            self._version = mine.hexdigest()
        return self._version

    def _file(self, commit: str, workflow: str, uid: str) -> Path | None:
        if self.dir is None:
            return None
        import hashlib

        name = hashlib.sha256(json.dumps([commit, workflow, uid]).encode()).hexdigest()
        return self.dir / self.version()[:16] / name[:2] / f"{name}.json"

    def _known(self, commit: str, workflow: str, uid: str) -> bool:
        """Whether the unit's fingerprint is held, read from its record where one is kept."""
        kept = self.kept.setdefault((commit, workflow), {})
        if uid in kept:
            return True
        path = self._file(commit, workflow, uid)
        if path is None:
            return False
        import plan_store

        try:
            doc = json.loads(plan_store.read_text(path))
        except (OSError, ValueError):
            return False
        got = doc.get("print", False) if isinstance(doc, dict) and doc.get("unit") == uid else False
        if not (got is None or isinstance(got, str) or (isinstance(got, dict) and set(got) == {ERROR})):
            return False
        kept[uid] = got
        return True

    def _read(self, commit: str, workflow: str) -> tuple[object, dict] | None:
        if (commit, workflow) not in self.read_at:
            import lane_digest

            text = self.show(commit, f"{WORKFLOW_DIR}/{workflow}")
            if text is None:
                self.read_at[(commit, workflow)] = None
            else:
                root = self.root
                co = lane_verdicts.checkout_at(root, commit)._replace(
                    lanes=lambda only, rev=commit: lane_digest.lanes(root, rev, only=only, judged=False))
                found = lane_verdicts.units(workflow, workflow_doc(text), lane_verdicts.parts_reader(co))
                self.read_at[(commit, workflow)] = (co, {u.id: u for u in found})
        return self.read_at[(commit, workflow)]

    def warm(self, commit: str, workflow: str, uids: list[str]) -> None:
        """Analyses at once the lanes of the units of `uids` whose fingerprints are not kept."""
        self.warm_all(commit, {workflow: uids})

    def warm_all(self, commit: str, asks: dict[str, list[str]]) -> None:
        """`warm` over every workflow's units at one commit: the lanes of all of them are planned
        and analysed in one call, which analyses them side by side once they are many
        (`lane_digest._make_all`)."""
        wanted: set[str] = set()
        co = None
        for workflow, uids in asks.items():
            unknown = [u for u in uids if not self._known(commit, workflow, u)]
            got = self._read(commit, workflow) if unknown else None
            if got is None:
                continue
            co, by_id = got
            wanted |= {by_id[u].lane for u in unknown if u in by_id and by_id[u].lane
                       and not by_id[u].unkeyed and (commit, by_id[u].lane) not in self.lanes_at}
        if wanted and co is not None:
            found = co.lanes(wanted)
            for lane in wanted:
                self.lanes_at[(commit, lane)] = {x["id"]: x for x in found if x["lane"] == lane}

    def __call__(self, commit: str, workflow: str, uid: str) -> str | None:
        import lane_digest

        kept = self.kept.setdefault((commit, workflow), {})
        if not self._known(commit, workflow, uid):
            try:
                kept[uid] = self._make(commit, workflow, uid)
            except lane_digest.DigestError as err:
                # The planner's refusal of a tree is a function of the tree and this code, as a
                # fingerprint is, and is kept as one; any other failure is asked again.
                kept[uid] = {ERROR: f"{type(err).__name__}: {err}"}
            self.new.add((commit, workflow, uid))
        got = kept[uid]
        if isinstance(got, dict):
            raise FingerprintError(str(got.get(ERROR)))
        return got

    def _make(self, commit: str, workflow: str, uid: str) -> str | None:
        import hashlib

        import runci_plan

        got = self._read(commit, workflow)
        if got is None:
            return None
        co, by_id = got
        unit = by_id.get(uid)
        if unit is None or unit.unkeyed:
            return None
        if unit.lane:
            if (commit, unit.lane) not in self.lanes_at:
                self.lanes_at[(commit, unit.lane)] = {x["id"]: x for x in co.lanes({unit.lane})}
            lanes = self.lanes_at[(commit, unit.lane)]
            ran = lane_verdicts.units_of(unit, lanes, runci_plan.PARTED_LANES)
            if not ran or any(lanes[u].get("opaque") or lanes[u].get("class") == "S" for u in ran):
                return None
            parts = [(u, co.digest(u)) for u in ran]
            if any(d is None for _, d in parts):
                return None
            digest = lane_verdicts.joint_digest(parts)
        else:
            digest = lane_verdicts.tree_digest(co.listing())
        doc = {"digest": digest, "job_def": unit.job_def, "env": unit.env, "runs_on": unit.runs_on,
               "uses": list(unit.uses), "matrix": [list(p) for p in unit.matrix]}
        return hashlib.sha256(json.dumps(doc, sort_keys=True).encode()).hexdigest()

    def keep(self) -> None:
        """Keeps the fingerprints made in this process, and the lane digests made for them
        (`lane_digest.keep_stores`). A store that cannot be written keeps nothing; nothing reads
        a fingerprint but this class, which then makes it again."""
        import lane_digest
        import plan_store

        new, self.new = self.new, set()
        for commit, workflow, uid in sorted(new):
            path = self._file(commit, workflow, uid)
            if path is None:
                continue
            try:
                plan_store.write_text(path, json.dumps({"unit": uid, "print": self.kept[(commit, workflow)][uid]},
                                                       sort_keys=True))
            except OSError:
                pass
        if self.dir is not None:
            lane_digest.keep_stores()


def local_prints(root: Path, show: Show) -> LocalPrints:
    """The fingerprints of the clone at `root` (`LocalPrints`), kept in the plan store."""
    return LocalPrints(root, show)


#: Where the answers of GitHub that never change are kept between readings (`plan_store.py`).
API_STORE = "commit-verdict/api"
#: The paths whose answer never changes: a commit, a comparison of two commits, an artifact's bytes.
IMMUTABLE = re.compile(r"^repos/[^/]+/[^/]+/(?:commits/[0-9a-f]{40}|compare/[0-9a-f]{40}\.\.\.[0-9a-f]{40}"
                       r"|actions/artifacts/\d+/zip)$")
#: The paths of what one run's latest attempt says, which stop changing once the run completed.
RUN_PATH = re.compile(r"^repos/[^/]+/[^/]+/actions/runs/(\d+)/(?:jobs|artifacts)\?")


class KeptFetch:
    """A `Fetch` that asks GitHub each path once in a reading, and keeps between readings the
    answers that never change (`IMMUTABLE`), and what a completed run's attempt says of its jobs
    and artifacts, keyed by its attempt and its last update, which a re-run moves. A run is known
    completed from a list of runs this reading asked (`workflow_runs`). `dir` None keeps nothing
    between readings."""

    def __init__(self, fetch: Fetch, dir: Path | None) -> None:
        self.fetch, self.dir = fetch, dir
        self.memo: dict[str, bytes] = {}
        self.finished: dict[int, str] = {}

    def _key(self, path: str) -> str | None:
        if IMMUTABLE.match(path):
            return path
        m = RUN_PATH.match(path)
        if m and int(m.group(1)) in self.finished:
            return f"{path}#{self.finished[int(m.group(1))]}"
        return None

    def _file(self, key: str) -> Path | None:
        if self.dir is None:
            return None
        import hashlib

        name = hashlib.sha256(key.encode()).hexdigest()
        return self.dir / name[:2] / name

    def __call__(self, path: str) -> bytes:
        if path in self.memo:
            return self.memo[path]
        key = self._key(path)
        kept = self._file(key) if key is not None else None
        got: bytes | None = None
        if kept is not None:
            import base64

            import plan_store

            try:
                got = base64.b64decode(plan_store.read_text(kept))
            except (OSError, ValueError):
                got = None
        if got is None:
            got = self.fetch(path)
            if kept is not None:
                import base64

                import plan_store

                try:
                    plan_store.write_text(kept, base64.b64encode(got).decode())
                except OSError:
                    pass
        self.memo[path] = got
        if "/runs?" in path:
            self._learn(got)
        return got

    def _learn(self, got: bytes) -> None:
        try:
            runs = json.loads(got).get("workflow_runs") or []
        except (ValueError, AttributeError):
            return
        for run in runs:
            if isinstance(run, dict) and run.get("status") == "completed" and "id" in run:
                self.finished[int(run["id"])] = f"{run.get('run_attempt') or 1}-{run.get('updated_at') or ''}"


def read_jobs(fetch: Fetch, repo: str, run_id: int) -> list[dict]:
    """Every job of a run's latest attempt."""
    out: list[dict] = []
    page = 1
    try:
        while True:
            doc = _json(fetch, f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page={page}")
            out.extend(doc["jobs"])
            if len(out) >= int(doc["total_count"]) or not doc["jobs"]:
                break
            page += 1
    except (KeyError, TypeError) as err:
        raise Unreadable(f"the jobs of run {run_id}: {err}") from err
    return out


def read_plan(fetch: Fetch, repo: str, run_id: int) -> dict | None:
    """The plan a run kept (its `lane-plan` artifact), or None when it kept none or it expired.
    One that cannot be read is None too: a step it reused then stays unjudged, never a pass."""
    try:
        listed = _json(fetch, f"repos/{repo}/actions/runs/{run_id}/artifacts?name={PLAN_ARTIFACT}")
        kept = [a for a in listed.get("artifacts") or [] if a.get("name") == PLAN_ARTIFACT and not a.get("expired")]
        if not kept:
            return None
        data = fetch(f"repos/{repo}/actions/artifacts/{int(kept[0]['id'])}/zip")
        with zipfile.ZipFile(io.BytesIO(data)) as zf:
            return json.loads(zf.read(PLAN_FILE))
    except (Unreadable, ValueError, KeyError, TypeError, zipfile.BadZipFile):
        return None


def git_show(root: Path) -> Show:
    """A reader of a file at a commit in the clone at `root`: None when the commit or file is not there."""
    def show(rev: str, path: str) -> str | None:
        done = subprocess.run(["git", "-C", str(root), "show", f"{rev}:{path}"], capture_output=True, text=True)
        return done.stdout if done.returncode == 0 else None
    return show


def workflow_doc(text: str | None) -> dict:
    """A workflow file read as YAML: one parse per text in a process (the same file stands at many
    commits), with libyaml's scanner where PyYAML has it, whose safe loader builds the same values
    as the pure one, at a tenth of its time."""
    if not text:
        return {}
    import copy

    if text not in _DOCS:
        import yaml

        _DOCS[text] = yaml.load(text, Loader=getattr(yaml, "CSafeLoader", yaml.SafeLoader)) or {}
    return copy.deepcopy(_DOCS[text])


#: The workflow files this process read (`workflow_doc`), by text.
_DOCS: dict[str, dict] = {}


def _contents(fetch: Fetch, repo: str, path: str, ref: str) -> str | None:
    import base64

    try:
        got = _json(fetch, f"repos/{repo}/contents/{path}?ref={ref}")
        return base64.b64decode(got["content"]).decode()
    except (Unreadable, KeyError, TypeError, ValueError):
        return None


def warm_neighbours(prints: Prints, sha: str, runs: list[RunRead], lanes: Iterable[str] | None = None) -> None:
    """Analyses at `sha`, before `table` asks a fingerprint, the lanes of every unit a neighbour's
    run judged, in one plan of the tree (`LocalPrints.warm_all`), and makes their fingerprints
    there, which every neighbour compares with; each neighbour's own commit is warmed by `in_range`
    for the units it is asked. A failure is left to the unit that asks, which names it. With
    `lanes`, the units of those lanes alone."""
    warm_all = getattr(prints, "warm_all", None)
    if warm_all is None:
        return
    asks: dict[str, set[str]] = {}
    for read in runs:
        if read.head is not None:
            unit_ids = unit_ids_of(read)
            rows = judged_rows(read, lanes)
            asks.setdefault(read.workflow, set()).update(uid_of(row, rows, unit_ids) for row in rows)
    try:
        warm_all(sha, {wf: sorted(uids) for wf, uids in asks.items()})
    except Exception:  # noqa: BLE001 -- asked again unit by unit, which names it
        return
    for wf, uids in asks.items():
        for uid in sorted(uids):
            try:
                prints(sha, wf, uid)
            except Exception:  # noqa: BLE001 -- kept or asked again where it is read
                pass


def read_commit(fetch: Fetch, repo: str, sha: str, at: str | None = None, workflows: list[str] | None = None,
                root: Path = ROOT, show: Show | None = None, prints: Prints | None = None,
                kept: Path | None | bool = True, lanes: Iterable[str] | None = None) -> dict:
    """The answer of `--sha` (module docstring). Refusal when `at` defines none of the workflows;
    Unreadable when the runs cannot be read. `kept` is where the answers that never change are
    kept (`KeptFetch`): the plan store's by default, None for nowhere. With `lanes` (`--lane`),
    the answer of those lanes' units: no other lane is analysed nor its runs read for a range."""
    lanes = list(lanes) if lanes else None
    import plan_store

    fetch = KeptFetch(fetch, plan_store.store(API_STORE, checkout=root) if kept is True else (kept or None))
    at = at or sha
    show = show or git_show(root)
    prints = prints or local_prints(root, show)
    names = list(workflows or lane_verdicts.WORKFLOWS)
    prefetch(fetch, [p for wf in names if show(at, f"{WORKFLOW_DIR}/{wf}") is not None for p in first_pages(repo, sha, wf)]
             + [f"repos/{repo}/commits/{sha}"])
    # The runs a commit owes are its own definition's: a commit before the table owes its push runs.
    nights = show(at, NIGHTS)
    dispatched = kinds_of(nights) if nights is not None else {}
    expected: list[Owed] = []
    defined = 0
    runs: list[RunRead] = []
    docs: dict[tuple[str, str], dict] = {}
    reads: dict[tuple[str, int], RunRead] = {}
    sound: dict[str, list[dict]] = {}
    for wf in names:
        path = f"{WORKFLOW_DIR}/{wf}"
        text = show(at, path)
        if text is None:
            continue
        defined += 1
        doc = workflow_doc(text)
        kinds = contexts_of(wf, doc, dispatched)
        expected += [o for o in owed(wf, doc, kinds) if lanes is None or o.lane in lanes]
        own = read_runs(fetch, repo, sha, wf)

        def read_of(run: dict, kind: str, wf: str = wf, path: str = path, doc: dict = doc) -> RunRead:
            run_id = int(run["id"])
            if (wf, run_id) not in reads:
                head = str(run.get("head_sha") or sha)
                if (head, wf) not in docs:
                    ran = show(head, path)
                    if ran is None:
                        ran = _contents(fetch, repo, path, head)
                    docs[(head, wf)] = workflow_doc(ran) if ran is not None else doc
                plan = read_plan(fetch, repo, run_id)
                commit = judged_commit(run)
                if plan and commit not in sound:
                    # No status read is no finding: a run's plan stands until --sound finds it unsound.
                    try:
                        sound[commit] = read_statuses(fetch, repo, commit)
                    except Unreadable:
                        sound[commit] = []
                unsound = unsound_runs(sound.get(commit, []), wf).get(run_id)
                if plan and unsound:
                    # Read as a plan not made: none of the passes it reused is inherited.
                    plan = {**plan, "failed": f"its plan broke its own rule ({unsound})"}
                reads[(wf, run_id)] = RunRead(run, wf, kind, read_jobs(fetch, repo, run_id), plan, docs[(head, wf)])
            return reads[(wf, run_id)]

        def covers(run: dict, kind: str) -> set[tuple[str, str]]:
            # The units a run judged, by (job, lane): a run whose plan was not made can end its jobs
            # well with every lane step skipped, and judge only the jobs it ran whole.
            return set(judged_rows(read_of(run, kind), lanes).values())

        def planned(run: dict, kind: str) -> bool:
            plan = read_of(run, kind).plan
            return bool(plan) and not plan.get("failed")

        # The kinds no run of which judged `sha` are read from the runs of that kind nearest it.
        wanted = [o for o in owed(wf, doc, kinds) if lanes is None or o.lane in lanes]
        near: dict[int, tuple[str, dict]] = {}
        for kind, _ in kinds:
            mine = [r for r in own if kind_of_run(r, kinds) == kind]
            owes = {(o.job_id, o.lane) for o in wanted if kind in o.kinds}
            for role, got in neighbour_runs(fetch, repo, sha, wf, kind, kinds, mine,
                                            lambda r, k=kind: covers(r, k), lambda r, k=kind: planned(r, k), owes):
                near.setdefault(int(got["id"]), (role, got))
        for run in own + [r for _, r in near.values()]:
            kind = kind_of_run(run, kinds)
            if kind is None:
                continue
            run_id = int(run["id"])
            read = read_of(run, kind)
            runs.append(read._replace(head=judged_commit(run), role=near[run_id][0]) if run_id in near else read)
    if not defined:
        raise Refusal(f"{at} defines none of the workflows {', '.join(names)}")
    warm_neighbours(prints, sha, runs, lanes)
    try:
        return {**table(sha, at, expected, runs, prints, lanes), "culprit_of": culprits_of(read_statuses(fetch, repo, sha))}
    finally:
        if hasattr(prints, "keep"):
            prints.keep()


#: The context of the commit status the change runs' bisection sets on the first red commit of a
#: unit (`hosted_ranges.CULPRIT_CONTEXT`): `first red: <unit> (<change run title>)`.
CULPRIT = re.compile(r"^first red: (?P<unit>\S+) \((?P<title>[^)]+)\)$")


def read_statuses(fetch: Fetch, repo: str, sha: str) -> list[dict]:
    """The commit statuses of `sha`, newest first (one page: a commit carries few)."""
    got = json.loads(fetch(f"repos/{repo}/commits/{sha}/statuses?per_page=100"))
    return got if isinstance(got, list) else []


#: The run a status names (its target).
TARGET_RUN = re.compile(r"/actions/runs/(\d+)(?:/|$)")


def unsound_runs(statuses: list[dict], workflow: str) -> dict[int, str]:
    """The runs of `workflow` whose plan `lane_verdicts.py --sound` found against its rule, by the
    newest `plan sound (<workflow>)` status naming each (statuses newest first), with its description."""
    context = f"{lane_verdicts.SOUND_CONTEXT} ({workflow})"
    newest: dict[int, dict] = {}
    for status in statuses:
        m = TARGET_RUN.search(str(status.get("target_url") or ""))
        if status.get("context") == context and m and int(m.group(1)) not in newest:
            newest[int(m.group(1))] = status
    return {run: str(s.get("description") or "") for run, s in newest.items() if s.get("state") == "failure"}


def culprits_of(statuses: list[dict]) -> list[dict]:
    """The units the change runs' bisection named this commit the first red of: the newest status
    of each `CULPRIT` context that says failure, as {unit, title, description, created_at}."""
    out: dict[str, dict] = {}
    for status in statuses:
        m = CULPRIT.match(str(status.get("context") or ""))
        if m is None or m.group(0) in out:
            continue
        out[m.group(0)] = {"unit": m.group("unit"), "title": m.group("title"), "state": status.get("state"),
                           "description": status.get("description"), "created_at": status.get("created_at")}
    return sorted((v for v in out.values() if v["state"] == "failure"), key=lambda v: (v["unit"], v["title"]))



def origin_repo(root: Path) -> str:
    done = subprocess.run(["git", "-C", str(root), "remote", "get-url", "origin"], capture_output=True, text=True)
    m = re.search(r"github\.com[:/]([^/]+)/([^/\s]+?)(?:\.git)?/?$", done.stdout.strip())
    if done.returncode != 0 or not m:
        raise Refusal(f"origin ({done.stdout.strip() or done.stderr.strip()}) is no GitHub repository: name it with --repo")
    return f"{m.group(1)}/{m.group(2)}"


def commit_of(root: Path, rev: str) -> str:
    done = subprocess.run(["git", "-C", str(root), "rev-parse", "--verify", f"{rev}^{{commit}}"],
                          capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"{rev} names no commit of this clone")
    return done.stdout.strip()


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failures.append(f"{name}: {detail}")

    # The readings of a fixture keep nothing in the plan store.
    import functools
    import tempfile

    read_unkept = functools.partial(read_commit, kept=None)
    sha = "a" * 40
    other = "b" * 40
    nights = json.dumps({"nights": [{"workflow": "ci.yml", "inputs": {"night": "true"}, "title": "CI night",
                                     "event": "workflow_dispatch"}],
                         "candidate": [{"workflow": "ci.yml", "inputs": {"night": "false"}, "title": "CI",
                                        "event": "workflow_dispatch"}]})
    push_if = lane_verdicts.PUSH_RUN
    night_if = lane_verdicts.NIGHT_RUN
    doc = {"on": {"push": {"branches": ["main"]}, "workflow_dispatch": {"inputs": {"night": {"type": "boolean"}}}},
           "jobs": {"plan": {"name": "plan"},
                    "test": {"name": "test", "if": push_if, "steps": [
                        {"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"},
                        {"name": "Layer L", "run": "bash scripts/run-ci.sh --layer L"}]},
                    "shard": {"name": "cost (" + EXPRESSION + " matrix.part }})", "if": push_if,
                              "strategy": {"matrix": {"part": ["1", "2"]}},
                              "steps": [{"name": "Layer C1cs", "run": "bash scripts/run-ci.sh --layer C1cs"}]},
                    "win": {"name": "windows dll", "if": push_if, "steps": [{"name": "build", "run": "make"}]},
                    "deep": {"name": "deep", "if": night_if, "steps": [
                        {"name": "Layer NEG", "run": "bash scripts/run-ci.sh --layer NEG"}]}}}
    kinds = contexts_of("ci.yml", doc, kinds_of(nights))
    want = owed("ci.yml", doc, kinds)
    expect("the units a commit owes, each by the runs whose jobs it is in",
           {(o.job_id, o.lane, o.kinds) for o in want} == {
               ("test", "C1", (PUSH, "CI")), ("test", "L", (PUSH, "CI")), ("shard", "C1cs", (PUSH, "CI")),
               ("win", "", (PUSH, "CI")), ("deep", "NEG", ("CI night",))}, want)

    def job(name: str, conclusion: str | None, steps: list[tuple[str, str | None]], at: str = "2026-12-10T01:00:00Z",
            status: str = "completed") -> dict:
        return {"name": name, "status": status, "conclusion": conclusion, "completed_at": at,
                "steps": [{"name": n, "conclusion": c} for n, c in steps]}

    def run(run_id: int, event: str, title: str, created: str = "2026-12-10T00:00:00Z", head: str = sha) -> dict:
        return {"id": run_id, "event": event, "display_title": title, "created_at": created, "head_sha": head,
                "status": "completed", "conclusion": "failure", "run_attempt": 1}

    plan = {"schema": lane_verdicts.SCHEMA, "failed": "", "units": [
        {"job": "test", "job_name": "test", "name": "Layer L", "lane": "L", "digest": "d-L",
         "reused": {"run": "77", "commit": other}},
        {"job": "shard", "job_name": "cost (2)", "name": "Layer C1cs", "lane": "C1cs", "digest": "d-cs2",
         "reused": {"run": "78", "commit": other, "job": "cost (2)"}},
        {"job": "test", "job_name": "test", "name": "Layer C1", "lane": "C1", "digest": "d-C1", "reused": None}]}
    push = RunRead(run(100, "push", "a subject"), "ci.yml", PUSH, [
        job("test", "failure", [("Layer C1", "failure"), ("Layer L", "skipped")]),
        job("cost (1)", "success", [("Layer C1cs", "success")]),
        job("windows dll", "success", [("build", "success")])], plan, doc)
    got = table(sha, sha, want, [push])
    by = {(u["job"], u["step"]): u for u in got["units"]}
    expect("a lane step's red is the unit's red, named with its run",
           by.get(("test", "Layer C1"), {}).get("verdict") == "fail" and
           {"lane": "C1", "job": "test", "step": "Layer C1", "conclusion": "failure", "run": 100} in got["reds"], got)
    expect("a step the plan reused is a pass inherited from the run that passed it",
           by.get(("test", "Layer L"), {}).get("conclusion") == REUSED
           and by[("test", "Layer L")]["inherited"] == {"run": "77", "commit": other, "job": "test"}
           and by[("test", "Layer L")]["verdict"] == "pass", by.get(("test", "Layer L")))
    expect("a matrix instance the plan reused has no job in the run and is still a pass",
           by.get(("cost (2)", "Layer C1cs"), {}).get("verdict") == "pass"
           and by[("cost (2)", "Layer C1cs")]["inherited"]["run"] == "78", sorted(by))
    expect("a job that runs no lane step is judged by its conclusion",
           by.get(("windows dll", ""), {}).get("verdict") == "pass", by.get(("windows dll", "")))
    change_kinds = kinds_of(json.dumps({
        "nights": [{"workflow": "w.yml", "inputs": {"night": "true"}, "title": "W night", "event": "workflow_dispatch"}],
        "change": [{"workflow": "w.yml", "inputs": {"night": "true", "change": "true"}, "title": "W change",
                    "event": "workflow_dispatch"}]}))["w.yml"]

    def layer(lane: str) -> dict:
        return {"runs-on": "ubuntu-22.04",
                "steps": [{"name": f"Layer {lane}", "run": f"bash scripts/run-ci.sh --layer {lane}"}]}

    night_if = lane_verdicts.NIGHT_RUN
    change_doc = {"jobs": {"a": {**layer("A"), "if": night_if},
                           "b": {**layer("B"), "if": f"{night_if} && {lane_verdicts.CHANGE_OFF}"}}}
    by_lane = {o.lane: o.kinds for o in owed("w.yml", change_doc, change_kinds)}
    # Red if a change run is not read as owing a change lane's unit, or as owing one kept to the night.
    expect("a change run owes the units of its night but those kept to the night",
           by_lane == {"A": ("W night", "W change"), "B": ("W night",)}, by_lane)
    # Red if an unjudged unit does not name the runs that owe it: a reader could not tell a unit the
    # night owes from one a change run does.
    expect("a unit owed by a run the commit has none of is unjudged: no run, owed by the night",
           {"lane": "NEG", "job": "deep", "step": "Layer NEG", "why": "no run", "owed_by": ["CI night"]}
           in got["unjudged"], got["unjudged"])
    expect("a red and an unjudged unit make the commit red", got["verdict"] == "red", got["verdict"])
    expect("the run is listed with its kind and whether it kept a plan",
           got["runs"] == [{"id": 100, "workflow": "ci.yml", "title": PUSH, "event": "push", "attempt": 1,
                            "status": "completed", "conclusion": "failure", "created_at": "2026-12-10T00:00:00Z",
                            "head_sha": sha, "plan": "kept", "range": False}], got["runs"])
    expect("a step's digest comes from the run's plan", by.get(("test", "Layer C1"), {}).get("digest") == "d-C1", by)

    # A newer candidate run that passes C1 at the same commit: a pass after a fail at one commit is a
    # flake, and a flake is a fail there (red-lifecycle.md 8), named by the run that failed.
    again = RunRead(run(101, "workflow_dispatch", f"CI @ {sha}", created="2026-12-10T02:00:00Z", head=other), "ci.yml",
                    "CI", [job("test", "success", [("Layer C1", "success"), ("Layer L", "success")],
                               at="2026-12-10T03:00:00Z")], None, doc)
    got2 = table(sha, sha, want, [push, again])
    by2 = {(u["job"], u["step"]): u for u in got2["units"]}
    # Red if the newer pass is the verdict: a retry would make the commit green.
    expect("a pass after a fail at one commit is flaky and reads fail, named by the run that failed",
           by2[("test", "Layer C1")]["verdict"] == "fail" and by2[("test", "Layer C1")]["flaky"]
           and by2[("test", "Layer C1")]["run"] == 100 and got2["verdict"] == "red"
           and {"lane": "C1", "job": "test", "step": "Layer C1", "conclusion": "failure", "run": 100} in got2["reds"],
           (by2[("test", "Layer C1")], got2["reds"]))
    expect("agreeing passes are not flaky", not by2[("test", "Layer L")]["flaky"], by2[("test", "Layer L")])

    # A plan its planner did not make reuses nothing: a skipped step is unjudged, never a pass.
    unmade = RunRead(run(102, "push", "s"), "ci.yml", PUSH, [
        job("test", "failure", [("Layer C1", "success"), ("Layer L", "skipped")])],
        {**plan, "failed": "PlanError: x"}, doc)
    got3 = table(sha, sha, want, [unmade])
    by3 = {(u["job"], u["step"]): u for u in got3["units"]}
    expect("a plan that failed reuses nothing", by3[("test", "Layer L")]["verdict"] == "unjudged"
           and by3[("test", "Layer L")]["why"] == "skipped", by3[("test", "Layer L")])
    expect("a run of the kind with no job of a unit owed: no job",
           {"lane": "", "job": "windows dll", "step": "", "why": "no job", "owed_by": ["push", "CI"]}
           in got3["unjudged"], got3["unjudged"])
    expect("the run of an unmade plan says so", got3["runs"][0]["plan"] == "unmade", got3["runs"])
    expect("no red and an unjudged unit is partial", got3["verdict"] == "partial", got3["verdict"])

    # A job in progress, and a cancelled one.
    live = RunRead(run(103, "push", "s"), "ci.yml", PUSH, [
        job("test", None, [], status="in_progress"),
        job("windows dll", "cancelled", [("build", "cancelled")])], None, doc)
    got4 = table(sha, sha, want, [live])
    by4 = {(u["job"], u["step"]): u for u in got4["units"]}
    expect("a job in progress is unjudged: in progress", by4[("test", "Layer C1")]["why"] == "in progress", by4)
    expect("a cancelled job unit is unjudged: cancelled", by4[("windows dll", "")]["why"] == "cancelled", by4)

    # Red when a run whose plan --sound found against its rule is missed, read from an older status of
    # it, or another workflow's or context's status is read as one (docs/design/red-lifecycle.md 7).
    statuses = [
        {"context": "plan sound (ci.yml)", "state": "failure", "description": "1 unit(s) against the plan's rule",
         "target_url": "https://github.com/o/r/actions/runs/201"},
        {"context": "plan sound (ci.yml)", "state": "success", "description": "ok",
         "target_url": "https://github.com/o/r/actions/runs/202"},
        {"context": "plan sound (ci.yml)", "state": "failure", "description": "old",
         "target_url": "https://github.com/o/r/actions/runs/202"},
        {"context": "plan sound (nightly.yml)", "state": "failure", "description": "n",
         "target_url": "https://github.com/o/r/actions/runs/203"},
        {"context": "jobs judged (ci.yml)", "state": "failure", "description": "j",
         "target_url": "https://github.com/o/r/actions/runs/204"}]
    expect("a run is unsound by the newest plan-sound status of its workflow naming it",
           unsound_runs(statuses, "ci.yml") == {201: "1 unit(s) against the plan's rule"}
           and unsound_runs(statuses, "nightly.yml") == {203: "n"}, unsound_runs(statuses, "ci.yml"))

    # Narrowing to lanes keeps only their units and makes the lists again.
    narrow = only(got, None, ["C1"])
    expect("--lane keeps only that lane's units", [u["lane"] for u in narrow["units"]] == ["C1"]
           and narrow["lanes"] == ["C1"] and narrow["verdict"] == "red" and not narrow["unjudged"], narrow)

    # Reading: the runs of a commit, a dispatch named for it, none named for another.
    pages: dict[str, object] = {
        f"repos/o/r/actions/workflows/ci.yml/runs?head_sha={sha}&per_page=100": {"workflow_runs": [
            run(100, "push", "a subject"), run(104, "workflow_dispatch", f"CI @ {other}")]},
        "repos/o/r/actions/workflows/ci.yml/runs?event=workflow_dispatch&per_page=100&page=1": {"workflow_runs": [
            run(101, "workflow_dispatch", f"CI @ {sha}", head=other), run(105, "workflow_dispatch", "CI night")]},
        "repos/o/r/actions/runs/100/jobs?per_page=100&page=1": {"total_count": 1, "jobs": [
            job("test", "success", [("Layer C1", "success"), ("Layer L", "success")])]},
        "repos/o/r/actions/runs/101/jobs?per_page=100&page=1": {"total_count": 0, "jobs": []},
        "repos/o/r/actions/runs/100/artifacts?name=lane-plan": {"artifacts": []},
        "repos/o/r/actions/runs/101/artifacts?name=lane-plan": {"artifacts": []},
        f"repos/o/r/commits/{sha}/statuses?per_page=100": [
            {"context": "first red: C1 (CI change)", "state": "failure", "description": "d", "created_at": "t2"},
            {"context": "first red: C1 (CI change)", "state": "success", "description": "old", "created_at": "t1"},
            {"context": "first red: L (CI change)", "state": "success", "description": "cleared", "created_at": "t3"},
            {"context": "ci.yml push range", "state": "failure", "description": "x", "created_at": "t0"}],
    }

    def fetch(path: str) -> bytes:
        if path not in pages:
            raise Unreadable(f"no page {path}")
        got = pages[path]
        return got if isinstance(got, bytes) else json.dumps(got).encode()

    files = {(sha, ".github/workflows/ci.yml"): json.dumps(doc), (other, ".github/workflows/ci.yml"): json.dumps(doc),
             (sha, "scripts/lib/nights.json"): nights}
    answer = read_unkept(fetch, "o/r", sha, workflows=["ci.yml"], show=lambda rev, p: files.get((rev, p)))
    expect("the runs of a commit: its head's, and a dispatch named for it, not one named for another",
           [r["id"] for r in answer["runs"]] == [101, 100], answer["runs"])
    # Red if a culprit status is missed, read from an older status of its context, or another
    # context (the push range's) is read as one.
    expect("the units the change runs' bisection named this commit the first red of",
           [(c["unit"], c["title"], c["description"]) for c in answer["culprit_of"]] == [("C1", "CI change", "d")],
           answer["culprit_of"])
    expect("a whole read gives the units their verdicts",
           {(u["job"], u["step"]): u["verdict"] for u in answer["units"]}.get(("test", "Layer C1")) == "pass", answer)
    try:
        read_unkept(fetch, "o/r", sha, workflows=["ci.yml"], show=lambda rev, p: None)
        expect("a commit that defines no workflow is refused", False, "answered")
    except Refusal:
        expect("a commit that defines no workflow is refused", True)

    # A commit whose own push run was replaced while it waited: the push run that judged it inside its
    # range gives its verdicts, unit by unit, where the unit's inputs are the same here and there.
    replaced, between, head, unmade = "c" * 40, "e" * 40, "d" * 40, "1" * 40
    cancelled = {**run(300, "push", "s", head=replaced), "conclusion": "cancelled"}
    pages.update({
        f"repos/o/r/actions/workflows/ci.yml/runs?head_sha={replaced}&per_page=100": {"workflow_runs": [cancelled]},
        "repos/o/r/actions/runs/300/jobs?per_page=1": {"total_count": 0, "jobs": []},
        "repos/o/r/actions/runs/300/jobs?per_page=100&page=1": {"total_count": 0, "jobs": []},
        "repos/o/r/actions/runs/300/artifacts?name=lane-plan": {"artifacts": []},
        f"repos/o/r/commits/{replaced}": {"commit": {"committer": {"date": "2026-12-10T00:00:00Z"}}},
        "repos/o/r/actions/workflows/ci.yml/runs?branch=main&event=push&per_page=100&page=1": {"workflow_runs": [
            {**run(302, "push", "t", created="2026-12-10T02:00:00Z", head=head)},
            {**run(301, "push", "u", created="2026-12-10T01:00:00Z", head=between), "conclusion": "cancelled"},
            {**run(3015, "push", "w", created="2026-12-10T01:30:00Z", head=unmade)},
            {**run(299, "push", "v", created="2026-12-09T23:00:00Z", head=other)}]},
        "repos/o/r/actions/runs/301/jobs?per_page=1": {"total_count": 0, "jobs": []},
        f"repos/o/r/compare/{replaced}...{between}": {"status": "ahead"},
        f"repos/o/r/compare/{replaced}...{head}": {"status": "ahead"},
        f"repos/o/r/compare/{replaced}...{unmade}": {"status": "ahead"},
        "repos/o/r/actions/runs/3015/jobs?per_page=100&page=1": {"total_count": 3, "jobs": [
            job("plan", "failure", [("plan", "failure")]),
            job("test", "success", [("Layer C1", "skipped"), ("Layer L", "skipped")]),
            job("windows dll", "success", [("build", "success")])]},
        "repos/o/r/actions/runs/3015/artifacts?name=lane-plan": {"artifacts": []},
        "repos/o/r/actions/runs/302/jobs?per_page=100&page=1": {"total_count": 1, "jobs": [
            job("test", "failure", [("Layer C1", "success"), ("Layer L", "failure")])]},
        "repos/o/r/actions/runs/302/artifacts?name=lane-plan": {"artifacts": []},
        "repos/o/r/actions/runs/299/jobs?per_page=100&page=1": {"total_count": 1, "jobs": [
            job("test", "success", [("Layer C1", "success"), ("Layer L", "success")])]},
        "repos/o/r/actions/runs/299/artifacts?name=lane-plan": {"artifacts": []},
        f"repos/o/r/commits/{replaced}/statuses?per_page=100": [],
    })
    files.update({(replaced, ".github/workflows/ci.yml"): json.dumps(doc), (head, ".github/workflows/ci.yml"): json.dumps(doc),
                  (replaced, "scripts/lib/nights.json"): nights})

    def prints(commit: str, workflow: str, uid: str) -> str | None:
        return {"test/C1": "same", "win": "w", "test/L": "here" if commit == replaced else "there"}.get(uid)

    ranged = read_unkept(fetch, "o/r", replaced, workflows=["ci.yml"], show=lambda rev, p: files.get((rev, p)),
                         prints=prints)
    by_r = {(u["job"], u["step"]): u for u in ranged["units"]}
    # Red if a replaced commit reads its own run's missing jobs as its verdict, inherits from a run
    # whose head does not hold it, or inherits a unit whose inputs moved between it and that head.
    expect("a replaced commit inherits the range run's verdict of a unit whose inputs did not move",
           by_r[("test", "Layer C1")]["verdict"] == "pass"
           and (by_r[("test", "Layer C1")]["inherited"] or {}).get("range_run") == 302
           and (by_r[("test", "Layer C1")]["inherited"] or {}).get("range_head") == head, by_r.get(("test", "Layer C1")))
    expect("a unit whose inputs moved since is not inherited: moved",
           by_r[("test", "Layer L")]["verdict"] == "unjudged" and by_r[("test", "Layer L")]["why"] == MOVED,
           by_r.get(("test", "Layer L")))
    def refusing(commit: str, workflow: str, uid: str) -> str | None:
        if uid == "test/L":
            raise ValueError("the planner refuses the tree")
        return prints(commit, workflow, uid)

    isolated = read_unkept(fetch, "o/r", replaced, workflows=["ci.yml"], show=lambda rev, p: files.get((rev, p)),
                           prints=refusing)
    by_i = {(u["job"], u["step"]): u for u in isolated["units"]}
    # Red if a fingerprint that cannot be read is let through (raised out of read_commit, or read as
    # moved or the same), or takes another unit's inherited verdict with it.
    expect("a fingerprint that cannot be read leaves that unit unjudged, and says why",
           by_i[("test", "Layer L")]["verdict"] == "unjudged"
           and by_i[("test", "Layer L")]["why"] == f"{UNREAD}: ValueError: the planner refuses the tree",
           by_i.get(("test", "Layer L")))
    expect("and every other unit keeps its inheritance",
           by_i[("test", "Layer C1")]["verdict"] == "pass"
           and (by_i[("test", "Layer C1")]["inherited"] or {}).get("range_run") == 302, by_i.get(("test", "Layer C1")))
    # Red if a reading asked for one lane made the fingerprint of another lane's unit, or answered
    # other than the whole answer narrowed to that lane; it reads no run that judged none of it.
    made: list[str] = []

    def counted(commit: str, workflow: str, uid: str) -> str | None:
        made.append(uid)
        return prints(commit, workflow, uid)

    one = read_unkept(fetch, "o/r", replaced, workflows=["ci.yml"], show=lambda rev, p: files.get((rev, p)),
                      prints=counted, lanes=["C1"])
    expect("a reading asked for one lane makes the fingerprints of that lane's units alone",
           made and set(made) == {"test/C1"} and {k: v for k, v in only(one, None, ["C1"]).items() if k != "runs"}
           == {k: v for k, v in only(ranged, None, ["C1"]).items() if k != "runs"}
           and {r["id"] for r in one["runs"]} < {r["id"] for r in ranged["runs"]}, made)
    # GitHub's answers: each path asked once in a reading; one that never changes, and a completed
    # run attempt's jobs, kept between readings; a run not known completed, or re-run, asked again.
    asked: list[str] = []
    answers = {"repos/o/r/commits/" + sha: b'{"c": 1}',
               "repos/o/r/actions/workflows/ci.yml/runs?event=push&per_page=100": json.dumps({"workflow_runs": [
                   {"id": 7, "status": "completed", "run_attempt": 1, "updated_at": "t1"},
                   {"id": 8, "status": "in_progress", "run_attempt": 1, "updated_at": "t1"}]}).encode(),
               "repos/o/r/actions/runs/7/jobs?per_page=100&page=1": b'{"jobs": []}',
               "repos/o/r/actions/runs/8/jobs?per_page=100&page=1": b'{"jobs": []}',
               "repos/o/r/actions/runs/9/jobs?per_page=100&page=1": b'{"jobs": []}'}

    def counted(path: str) -> bytes:
        asked.append(path)
        return answers[path]

    listing = "repos/o/r/actions/workflows/ci.yml/runs?event=push&per_page=100"
    with tempfile.TemporaryDirectory() as api_dir:
        one = KeptFetch(counted, Path(api_dir))
        for p in ("repos/o/r/commits/" + sha, "repos/o/r/commits/" + sha, listing,
                  "repos/o/r/actions/runs/7/jobs?per_page=100&page=1", "repos/o/r/actions/runs/8/jobs?per_page=100&page=1",
                  "repos/o/r/actions/runs/9/jobs?per_page=100&page=1"):
            one(p)
        first_asks = list(asked)
        asked.clear()
        two = KeptFetch(counted, Path(api_dir))
        two("repos/o/r/commits/" + sha)
        two(listing)
        for p in ("repos/o/r/actions/runs/7/jobs?per_page=100&page=1", "repos/o/r/actions/runs/8/jobs?per_page=100&page=1"):
            two(p)
        second_asks = list(asked)
    # Red if a path is asked twice in a reading, an immutable answer or a completed attempt's jobs
    # is asked again by a later reading, or a run in progress or unknown is read from the store.
    expect("each path is asked once in a reading", first_asks.count("repos/o/r/commits/" + sha) == 1
           and len(first_asks) == 5, first_asks)
    expect("a later reading asks only the list and what may still change",
           second_asks == [listing, "repos/o/r/actions/runs/8/jobs?per_page=100&page=1"], second_asks)

    # A fingerprint is kept per commit and workflow under the reading code's version, and a second
    # reading of the commit reads it back instead of analysing its lanes again.
    class Counted(LocalPrints):
        made = 0

        def version(self) -> str:
            return self.tag

        def _make(self, commit: str, workflow: str, uid: str) -> str | None:
            Counted.made += 1
            return f"fp-{commit[:1]}-{uid}"

    with tempfile.TemporaryDirectory() as kept_dir:
        first = Counted(ROOT, lambda rev, p: None, Path(kept_dir))
        first.tag = "v1"
        a1 = [first(replaced, "ci.yml", u) for u in ("test/C1", "test/L", "test/C1")]
        first.keep()
        second = Counted(ROOT, lambda rev, p: None, Path(kept_dir))
        second.tag = "v1"
        a2 = [second(replaced, "ci.yml", u) for u in ("test/C1", "test/L")]
        made_then = Counted.made
        other_code = Counted(ROOT, lambda rev, p: None, Path(kept_dir))
        other_code.tag = "v2"
        other_code(replaced, "ci.yml", "test/C1")
        made_other = Counted.made
        before = {p: p.read_bytes() for p in Path(kept_dir).rglob("*") if p.is_file()}
        third = Counted(ROOT, lambda rev, p: None, Path(kept_dir))
        third.tag = "v1"
        third(replaced, "ci.yml", "test/X")
        third.keep()
        after = {p: p.read_bytes() for p in Path(kept_dir).rglob("*") if p.is_file()}
    # Red if a fingerprint is made twice in one reading, not read back by the next, or read back by
    # code of another version.
    expect("a fingerprint is made once, kept, and read back by a later reading of the same code",
           a1 == ["fp-c-test/C1", "fp-c-test/L", "fp-c-test/C1"] and a2 == a1[:2] and made_then == 2,
           (a1, a2, made_then))
    expect("code of another version makes it again", made_other == 3, made_other)
    # Red if a reading that made another unit of the same commit writes a kept file again: one
    # record a unit, so a name holds one content whichever reading wrote it.
    expect("a fingerprint's record is written once, whatever else a later reading makes",
           len(before) == 2 and len(after) == 3 and all(after[p] == b for p, b in before.items()),
           (sorted(map(str, before)), sorted(map(str, after))))
    # Red if a run whose plan was not made is taken for the whole range: it judged the job it ran
    # whole and skipped every lane step, and the next run that holds the commit judged those.
    expect("past a run whose plan was not made, the next one on that side is read too",
           [(r["id"], r["range"]) for r in ranged["runs"]] == [(300, False), (3015, True), (302, True), (299, True)],
           ranged["runs"])
    expect("the unmade plan's run gives the job it ran, the next run the lane steps",
           by_r[("windows dll", "")]["run"] == 3015 and by_r[("test", "Layer C1")]["run"] == 302, by_r)
    expect("a unit the range run gave its verdict asks no earlier run; a moved one asks it, and is moved there too",
           by_r[("test", "Layer C1")]["run"] == 302 and by_r[("test", "Layer L")]["why"] == MOVED, by_r)

    # A unit a night owes alone (a formal-model shard) at a commit no night judged: the nearest night's
    # verdict of each shard by the shard's fingerprint, and of a shard that night's plan reused, the pass
    # it reused, named with both runs.
    fm_doc = {"on": {"workflow_dispatch": {"inputs": {"sha": {"type": "string"}}}},
              "jobs": {"plan": {"name": "plan"},
                       "formal-models": {"name": "formal (Layer FM, shard " + EXPRESSION + " matrix.shard }})",
                                         "strategy": {"matrix": {"shard": ["0", "1", "2"]}},
                                         "steps": [{"name": "Layer FM", "run": "bash scripts/run-ci.sh --layer FM"}]}}}
    early, held = "f" * 40, "9" * 40
    night_plan = {"schema": lane_verdicts.SCHEMA, "failed": "", "units": [
        {"id": "formal-models/FM/2", "job": "formal-models", "job_name": "formal (Layer FM, shard 2)",
         "name": "Layer FM", "lane": "FM", "digest": "d-FM2", "reused": {"run": "390", "commit": held}}]}
    kept = io.BytesIO()
    with zipfile.ZipFile(kept, "w") as zf:
        zf.writestr(PLAN_FILE, json.dumps(night_plan))
    pages.update({
        f"repos/o/r/actions/workflows/nightly.yml/runs?head_sha={replaced}&per_page=100": {"workflow_runs": []},
        "repos/o/r/actions/workflows/nightly.yml/runs?event=workflow_dispatch&per_page=100&page=1": {"workflow_runs": [
            {**run(400, "workflow_dispatch", f"Nightly @ {early}", created="2026-12-09T20:00:00Z", head=early)}]},
        "repos/o/r/actions/runs/400/jobs?per_page=100&page=1": {"total_count": 2, "jobs": [
            job("formal (Layer FM, shard 0)", "success", [("Layer FM", "success")]),
            job("formal (Layer FM, shard 1)", "failure", [("Layer FM", "failure")])]},
        "repos/o/r/actions/runs/400/artifacts?name=lane-plan": {"artifacts": [
            {"id": 9, "name": PLAN_ARTIFACT, "expired": False}]},
        "repos/o/r/actions/artifacts/9/zip": kept.getvalue(),
    })
    files.update({(replaced, ".github/workflows/nightly.yml"): json.dumps(fm_doc),
                  (early, ".github/workflows/nightly.yml"): json.dumps(fm_doc),
                  (replaced, "scripts/lib/nights.json"): json.dumps(
                      {"nights": [{"workflow": "nightly.yml", "inputs": {}, "title": "Nightly", "event": None}]})})

    def fm_prints(commit: str, workflow: str, uid: str) -> str | None:
        return {"formal-models/FM/0": "s0", "formal-models/FM/2": "s2",
                "formal-models/FM/1": f"s1-{commit}"}.get(uid)

    fm = read_unkept(fetch, "o/r", replaced, workflows=["nightly.yml"], show=lambda rev, p: files.get((rev, p)),
                     prints=fm_prints)
    by_f = {u["job"]: u for u in fm["units"]}
    # Red if a commit no night ran reads a night-only shard as no run though a night judged the same
    # inputs, takes a shard whose inputs moved, or loses the pass a night's plan reused.
    expect("a shard a night judged with the same fingerprint is the commit's verdict, by an earlier run",
           by_f["formal (Layer FM, shard 0)"]["verdict"] == "pass"
           and (by_f["formal (Layer FM, shard 0)"]["inherited"] or {}).get("by") == EARLIER
           and (by_f["formal (Layer FM, shard 0)"]["inherited"] or {}).get("range_head") == early, by_f)
    expect("a shard whose fingerprint moved since that night is moved",
           by_f["formal (Layer FM, shard 1)"]["why"] == MOVED, by_f.get("formal (Layer FM, shard 1)"))
    expect("a shard that night's plan reused is the pass it reused, read over the night",
           by_f["formal (Layer FM, shard 2)"]["verdict"] == "pass"
           and by_f["formal (Layer FM, shard 2)"]["inherited"]["run"] == "390"
           and by_f["formal (Layer FM, shard 2)"]["inherited"]["commit"] == held
           and by_f["formal (Layer FM, shard 2)"]["inherited"]["range_run"] == 400, by_f.get("formal (Layer FM, shard 2)"))
    pages.pop("repos/o/r/actions/runs/100/jobs?per_page=100&page=1")
    try:
        read_unkept(fetch, "o/r", sha, workflows=["ci.yml"], show=lambda rev, p: files.get((rev, p)))
        expect("jobs that cannot be read are unreadable", False, "answered")
    except Unreadable:
        expect("jobs that cannot be read are unreadable", True)

    # gh: a transient failure is asked again, another is not.
    calls: list[int] = []

    def flaky_gh(argv, capture_output):  # noqa: ARG001 -- the signature of subprocess.run
        calls.append(1)
        if len(calls) < 2:
            return subprocess.CompletedProcess(argv, 1, b"", b"HTTP 502: Bad Gateway")
        return subprocess.CompletedProcess(argv, 0, b"{}", b"")

    expect("a transient failure of gh is asked again",
           gh_fetch("x", flaky_gh, lambda _s: None, lambda: ()) == b"{}" and len(calls) == 2, calls)
    try:
        gh_fetch("x", lambda argv, capture_output: subprocess.CompletedProcess(argv, 1, b"", b"HTTP 404"),
                 lambda _s: None, lambda: ())
        expect("a lasting failure of gh is unreadable", False, "returned")
    except Unreadable:
        expect("a lasting failure of gh is unreadable", True)

    # gh: a job's log, which holds terminal escape sequences, is read by a newer gh only with the
    # flag, and an older gh is never asked with it. Red if gh_fetch asks without the probe's flags,
    # or the probe answers the flag where gh refused it.
    def newer_gh(argv, capture_output):  # noqa: ARG001 -- the signature of subprocess.run
        if argv[-1] == "--help":
            return subprocess.CompletedProcess(argv, 0, b"Usage:  gh api <endpoint> [flags]", b"")
        if GH_ESCAPES_FLAG in argv:
            return subprocess.CompletedProcess(argv, 0, b"\x1b[36;1mlog\x1b[0m", b"")
        return subprocess.CompletedProcess(argv, 1, b"", b"the response contains terminal escape sequences; "
                                           b"pass --allow-escape-sequences to output it anyway")

    def older_gh(argv, capture_output):  # noqa: ARG001 -- the signature of subprocess.run
        if GH_ESCAPES_FLAG in argv:
            return subprocess.CompletedProcess(argv, 1, b"", b"unknown flag: --allow-escape-sequences")
        return subprocess.CompletedProcess(argv, 0, b"\x1b[36;1mlog\x1b[0m", b"")

    asked: list[list[str]] = []

    def probe_seen(gh):
        def run(argv, capture_output):
            asked.append(list(argv))
            return gh(argv, capture_output)
        return run

    newer_flags = gh_api_flags(probe_seen(newer_gh))
    older_flags = gh_api_flags(probe_seen(older_gh))
    expect("the probe names the flag where gh knows it and none where gh refuses it, asking only for help",
           newer_flags == (GH_ESCAPES_FLAG,) and older_flags == ()
           and all(a[-1] == "--help" for a in asked), (newer_flags, older_flags, asked))
    log = "repos/o/r/actions/jobs/7/logs"
    expect("a log a newer gh holds back without the flag is read with the probe's flags",
           gh_fetch(log, newer_gh, lambda _s: None, lambda: newer_flags) == b"\x1b[36;1mlog\x1b[0m")
    expect("an older gh reads the log asked with the probe's flags, which are none",
           gh_fetch(log, older_gh, lambda _s: None, lambda: older_flags) == b"\x1b[36;1mlog\x1b[0m")
    try:
        gh_fetch(log, newer_gh, lambda _s: None, lambda: ())
        expect("a newer gh asked without the flag holds the log back", False, "returned")
    except Unreadable as err:
        expect("a newer gh asked without the flag holds the log back", "escape sequences" in str(err), str(err))

    def refused(why: str) -> Fetch:
        def fetch(_path: str) -> bytes:
            raise Unreadable(f"gh api x: gh: {why}")
        return fetch

    expect("a log GitHub keeps no more is none", job_log("o/r", 7, refused("Not Found (HTTP 404)")) is None
           and job_log("o/r", 7, refused("Gone (HTTP 410)")) is None and job_log("o/r", 7, lambda _p: b"a\n") == "a\n")
    try:
        job_log("o/r", 7, refused("the response contains escape sequences"))
        expect("a log held back is no log that is not there", False, "returned")
    except Unreadable:
        expect("a log held back is no log that is not there", True)

    no_night = [k for k in kinds if k[0] != "CI night"]
    expect("a unit of a night the table does not name is a finding, and one it names is not",
           unowed("ci.yml", doc, no_night) == ["UNOWED ci.yml [deep]: lane NEG runs on no run of the push or of "
                                              f"{NIGHTS}, so no run judges it at any commit"]
           and not unowed("ci.yml", doc, kinds), unowed("ci.yml", doc, no_night))

    expect("the command line refuses a missing --sha with exit 2", main([]) == USAGE)

    for line in failures:
        print(f"commit-verdict selftest: FAILED {line}")
    print(f"commit-verdict selftest: {cases - len(failures)}/{cases} passed")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="commit_verdict.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--sha", metavar="SHA")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--at", metavar="REV")
    ap.add_argument("--repo", metavar="OWNER/NAME")
    ap.add_argument("--workflow", metavar="FILE", action="append")
    ap.add_argument("--lane", metavar="LANE", action="append")
    ap.add_argument("--root", metavar="DIR", type=Path, default=ROOT,
                    help="the clone read (default: the one this file is in); this code may run from anywhere")
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return USAGE if exit_.code else ANSWERED
    if args.selftest:
        return selftest()
    root = args.root.resolve()
    if args.check:
        return check(root)
    try:
        sha = commit_of(root, args.sha)
        at = commit_of(root, args.at) if args.at else sha
        repo = args.repo or origin_repo(root)
        answer = read_commit(gh_fetch, repo, sha, at, args.workflow, root=root, lanes=args.lane)
    except Refusal as err:
        print(f"commit-verdict: {err}", file=sys.stderr)
        return USAGE
    except Unreadable as err:
        print(f"commit-verdict: the runs could not be read: {err}", file=sys.stderr)
        return UNREADABLE
    print(json.dumps(only(answer, args.workflow, args.lane), sort_keys=True))
    return ANSWERED


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
